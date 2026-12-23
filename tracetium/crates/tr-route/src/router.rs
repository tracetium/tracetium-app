//! Editor-facing interactive routing session:
//! `start` → `update`* → (`switch_layer`)* → `commit` | `cancel`.
//! The [`Transaction`] is in router items; `crate::model::to_model_edit` maps it to tr-model.

use crate::geom::{Coord, Pt, PtExt};
use crate::item::{ClearanceProvider, Item, ItemId, LayerId, NetId, Shape, WithMargin};
use crate::line::{head_shape, round_corners, ArcCorner, CornerMode};
use crate::reround::reround_arcs;
use crate::shove::{shove, shove_head, Head, ShoveError, ShoveResult, ShoveSettings, ViaSpec};
use crate::walkaround::{
    path_collisions, walkaround, TrackStyle, WalkPolicy, WalkResult, WalkStatus,
};
use std::collections::{BTreeMap, BTreeSet};

use crate::search::{walk_or_search_cached, SearchCache, SearchSettings};
use crate::world::World;
use std::cell::RefCell;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RouteMode {
    /// Draw exactly what the cursor asks for; report collisions for highlighting.
    HighlightCollisions,
    /// Go around obstacles; never create a violation.
    Walkaround,
    /// Push & shove movable track chains and vias (locked copper and pads stay); when blocked:
    /// walkaround or head limiting ([`RouteSettings::shove_fallback`], DESIGN.md §3.3).
    Shove,
    /// Hug first, push only where needed (DESIGN.md §3.98): the walkaround head when it reaches
    /// the cursor – nothing is moved –, otherwise exactly [`RouteMode::Shove`].
    HugAndPush,
    /// The proposed head cut at the first obstacle: the longest prefix that collides with
    /// nothing; nothing is moved and nothing is walked around (DESIGN.md §3.98).
    StopAtFirst,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RouteSettings {
    pub mode: RouteMode,
    pub corner: CornerMode,
    pub width: Coord,
    pub via_diameter: Coord,
    /// Drill of vias placed on layer change (exported with the transaction).
    pub via_hole: Coord,
    /// Layer span of vias placed on layer change.
    pub via_layers: (LayerId, LayerId),
    pub max_walk_iterations: u32,
    pub shove: ShoveSettings,
    /// Grid-search fallback when the walkaround cannot reach the cursor (None = off).
    pub search: Option<SearchSettings>,
    /// Tidy walkaround results (corner cutting in the corner mode, clean-checked).
    pub optimize: bool,
    /// Arc corners: radius of the tangent arc replacing each corner (0 = sharp corners);
    /// reduced (½, ¼) or dropped per corner when the arc would collide.
    pub arc_radius: Coord,
    /// What Shove mode does when the full head cannot be shoved.
    pub shove_fallback: ShoveFallback,
    /// Shoved imported arcs get arcs again (preview and commit, [`crate::reround`]).
    pub reround_arcs: bool,
}

/// Shove mode behaviour when the head runs into copper that cannot give way.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShoveFallback {
    /// Walk around (may reach the cursor along a different path).
    Walkaround,
    /// Stop the head at the longest prefix (along the proposed path) that still shoves.
    Limit,
}

impl Default for RouteSettings {
    fn default() -> Self {
        RouteSettings {
            mode: RouteMode::Walkaround,
            corner: CornerMode::Mitred45 {
                diagonal_first: false,
            },
            width: tr_model::mm(0.2),
            via_diameter: tr_model::mm(0.6),
            via_hole: tr_model::mm(0.3),
            via_layers: (0, 1),
            max_walk_iterations: 64,
            shove: ShoveSettings::default(),
            search: Some(SearchSettings::default()),
            arc_radius: 0,
            optimize: true,
            shove_fallback: ShoveFallback::Walkaround,
            reround_arcs: true,
        }
    }
}

/// One edit transaction (what `commit` hands to the editor's undo stack).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Transaction {
    pub added: Vec<Item>,
    pub removed: Vec<ItemId>,
    pub modified: Vec<Item>,
    /// Arc corners of the new copper; their chords are in `added` (export replaces them).
    pub arcs: Vec<NewArc>,
}

/// An arc corner of routed copper.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NewArc {
    pub arc: ArcCorner,
    pub layer: LayerId,
    pub width: Coord,
    pub net: NetId,
}

/// What the editor draws while routing.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Preview {
    /// Proposed new copper (fixed part + head), ids are 0.
    pub items: Vec<Item>,
    /// Items that collide with the proposal (HighlightCollisions mode).
    pub collisions: Vec<ItemId>,
    /// New geometry of items moved by shove (ids 0), over the whole session (earlier
    /// stretches too); replaces `removed`.
    pub changed: Vec<Item>,
    /// Items of the board passed to [`Router::new`] replaced by `changed` (sorted).
    pub removed: Vec<ItemId>,
    /// Why shove fell back to walkaround (None if shove succeeded or was not used).
    pub shove_fallback: Option<ShoveError>,
    /// True if the head reaches the cursor.
    pub reached: bool,
    /// Arc corners of `items` and re-rounded shoved arcs in `changed` (drawn as arcs by the
    /// editor; `items` / `changed` hold their chords).
    pub arcs: Vec<NewArc>,
    /// Shove diagnostics of the current head (zero without a shove).
    pub shove: crate::shove::ShoveStats,
    /// Where the current head may be cut ([`Router::commit_to`]): its anchor, the end of every
    /// straight piece (the start of the arc when an arc corner follows) and the reached point.
    /// The last straight piece – with the arc that leads into it – is what an editor draws as
    /// the look-ahead segment.
    pub corners: Vec<Pt>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RouteError {
    NotRouting,
    StartBlocked,
    ViaBlocked,
    /// [`Router::commit_to`]: the head has no corner with that index.
    NoSuchCorner,
    /// [`Router::commit_to`]: the copper up to the corner cannot be placed on its own (the
    /// shove of the shorter head fails); the session goes on unchanged.
    PrefixBlocked,
}

pub struct Router<'w> {
    base: &'w World,
    /// Working copy, created on the first layer change that has to fix shoved copper.
    work: Option<World>,
    cp: &'w dyn ClearanceProvider,
    pub settings: RouteSettings,
    active: Option<Active>,
    /// Search raster of the current stretch (same obstacles until the next layer change).
    search_cache: RefCell<SearchCache>,
    /// Caller's tag for the clearance provider (see [`Router::with_search_cache`]).
    rules_tag: u64,
    /// Cursor of the last update (run 83: an unsettled head is settled before it is fixed).
    last_cursor: Option<Pt>,
    /// Where the head of the last commit ended (R-Q-129).
    committed_end: Option<Pt>,
}

struct Active {
    net: NetId,
    layer: LayerId,
    /// Already-fixed copper (segments before the last via).
    fixed: Vec<Item>,
    /// Where the current head starts.
    anchor: Pt,
    /// Current head path (anchor .. reached point).
    head: Vec<Pt>,
    /// Arc corners of the current head.
    arcs: Vec<ArcCorner>,
    /// Arc corners of the fixed stretches.
    fixed_arcs: Vec<NewArc>,
    /// Result of the last successful shove for the current head.
    shoved: ShoveResult,
    /// Base items removed by already-fixed stretches (layer changes).
    done_removed: BTreeSet<ItemId>,
    /// Items inserted into the working copy by already-fixed stretches (by work id).
    done_added: BTreeMap<ItemId, Item>,
    /// Work ids in `done_added` that are routed copper (fixed head tracks and vias), not
    /// shoved copies.
    done_routed: BTreeSet<ItemId>,
}

impl<'w> Router<'w> {
    pub fn new(world: &'w World, cp: &'w dyn ClearanceProvider, settings: RouteSettings) -> Self {
        Router {
            base: world,
            work: None,
            cp,
            settings,
            active: None,
            search_cache: RefCell::new(SearchCache::default()),
            rules_tag: 0,
            last_cursor: None,
            committed_end: None,
        }
    }

    /// Reuse the search raster of an earlier router (the editor creates a router per frame
    /// because it borrows world and rules; the raster costs most of a cold frame). The cache
    /// is kept only if it was built on a world with the same content stamp as `world` and the
    /// caller's `rules_tag` is the same – the tag must change whenever the clearance provider
    /// may answer differently (e.g. the board revision plus any rule-affecting setting).
    /// Results are identical with and without the cache.
    pub fn with_search_cache(mut self, cache: SearchCache, rules_tag: u64) -> Self {
        self.rules_tag = rules_tag;
        *self.search_cache.get_mut() = cache;
        self.reset_search_cache();
        self
    }

    /// Hand the search raster back to the caller for the next frame's router.
    pub fn take_search_cache(&mut self) -> SearchCache {
        std::mem::take(self.search_cache.get_mut())
    }

    /// Drop the raster unless it belongs to the current obstacle world and rules.
    fn reset_search_cache(&self) {
        let ctx = (self.world().stamp(), self.rules_tag);
        let mut c = self.search_cache.borrow_mut();
        if c.ctx != Some(ctx) {
            c.clear();
            c.ctx = Some(ctx);
        }
    }

    fn world(&self) -> &World {
        self.work.as_ref().unwrap_or(self.base)
    }

    pub fn is_routing(&self) -> bool {
        self.active.is_some()
    }

    fn style(&self, a: &Active) -> TrackStyle {
        TrackStyle {
            width: self.settings.width,
            net: a.net,
            layer: a.layer,
        }
    }

    pub fn start(&mut self, p: Pt, layer: LayerId, net: NetId) -> Result<(), RouteError> {
        let a = Active {
            net,
            layer,
            fixed: Vec::new(),
            anchor: p,
            head: vec![p],
            arcs: Vec::new(),
            fixed_arcs: Vec::new(),
            shoved: ShoveResult::default(),
            done_removed: BTreeSet::new(),
            done_added: BTreeMap::new(),
            done_routed: BTreeSet::new(),
        };
        self.work = None;
        self.reset_search_cache();
        self.search_cache.get_mut().stash_pending();
        self.last_cursor = None;
        if self.settings.mode != RouteMode::HighlightCollisions {
            let probe = self.style(&a).segment(p, p);
            if !self.world().is_clear(&probe, self.cp) {
                return Err(RouteError::StartBlocked);
            }
        }
        self.active = Some(a);
        Ok(())
    }

    pub fn update(&mut self, cursor: Pt) -> Result<Preview, RouteError> {
        self.active.as_ref().ok_or(RouteError::NotRouting)?;
        // run 83: a grid search may pause at its frame budget and resume in the next update
        // with the same input (`is_settled`)
        self.search_cache.get_mut().begin_update(cursor);
        let r = self.update_inner(cursor);
        self.search_cache.get_mut().end_update();
        self.last_cursor = Some(cursor);
        r
    }

    /// Updates at the last cursor until settled (a paused search finishes).
    fn settle(&mut self) {
        while !self.is_settled() {
            let Some(c) = self.last_cursor else { break };
            if self.update(c).is_err() {
                break;
            }
        }
    }

    /// The last update is final: no grid search of it paused at
    /// [`SearchSettings::frame_expansions`]. Otherwise further updates at the same cursor
    /// continue the search (each within about one frame budget) and settle on the result of
    /// the uninterrupted search – call `update` on idle frames until this holds.
    pub fn is_settled(&self) -> bool {
        !self.search_cache.borrow().is_pending()
    }

    fn update_inner(&mut self, cursor: Pt) -> Result<Preview, RouteError> {
        let a = self.active.as_ref().ok_or(RouteError::NotRouting)?;
        let style = self.style(a);
        let proposal = head_shape(a.anchor, cursor, self.settings.corner);
        let walk = |proposal: Vec<Pt>| {
            let it = self.settings.max_walk_iterations;
            let WalkResult { path, status, .. } = match &self.settings.search {
                Some(ss) => walk_or_search_cached(
                    self.world(),
                    self.cp,
                    &style,
                    proposal,
                    WalkPolicy::Shortest,
                    it,
                    ss,
                    Some(&mut self.search_cache.borrow_mut()),
                ),
                None => walkaround(
                    self.world(),
                    self.cp,
                    &style,
                    proposal,
                    WalkPolicy::Shortest,
                    it,
                ),
            };
            // tidy the walk (it wanders through gaps): corner cutting in the corner mode,
            // every new segment checked against the board
            let path = if self.settings.optimize {
                let w = self.world();
                let clean = |a: Pt, b: Pt| w.is_clear(&style.segment(a, b), self.cp);
                let _p = crate::prof::scope("optimize");
                crate::shove::optimize_path_mode(&path, self.settings.corner, &clean)
            } else {
                path
            };
            (path, status == WalkStatus::Done)
        };
        let mut shoved = ShoveResult::default();
        let mut fallback = None;
        let radius = self.settings.arc_radius;
        let tol = crate::model::arc_tolerance();
        // arc corners on a clean path: keep only arcs whose chords stay clean
        let round_checked = |p: Vec<Pt>| -> (Vec<Pt>, Vec<ArcCorner>) {
            if radius <= 0 {
                return (p, Vec::new());
            }
            // the exported arc bulges up to `tol` outside its chords: check the chords fatter
            let fat = TrackStyle {
                width: style.width + 2 * tol,
                ..style
            };
            let ok = |q: &[Pt]| path_collisions(self.world(), self.cp, &fat, q).is_empty();
            round_corners(&p, radius, tol, &ok)
        };
        // hug first: the walkaround head when it reaches, else the shove branch below
        let mut hugged = None;
        let mode = match self.settings.mode {
            RouteMode::HugAndPush => {
                let (p, r) = walk(proposal.clone());
                if r {
                    hugged = Some(p);
                    RouteMode::Walkaround
                } else {
                    RouteMode::Shove
                }
            }
            m => m,
        };
        let (head, collisions, reached, arcs) = match mode {
            RouteMode::HugAndPush => unreachable!("resolved above"),
            RouteMode::StopAtFirst => {
                let (rounded, arcs) = if radius > 0 {
                    round_corners(&proposal, radius, tol, &|_| true)
                } else {
                    (proposal, Vec::new())
                };
                let st = if arcs.is_empty() {
                    style
                } else {
                    TrackStyle {
                        width: style.width + 2 * tol,
                        ..style
                    }
                };
                // like `limit_head`: the bisection lands within a nanometre of first contact –
                // keep `SNAP_MARGIN` so the file-grid snap of the editor cannot take it under
                let margin = WithMargin(self.cp, crate::item::SNAP_MARGIN);
                let hit = |f: f64| {
                    let pre = prefix_arcs(&rounded, &arcs, f).0;
                    !path_collisions(self.world(), &margin, &st, &pre).is_empty()
                };
                if !hit(1.0) {
                    (rounded, Vec::new(), true, arcs)
                } else {
                    let (mut lo, mut hi) = (0.0, 1.0);
                    for _ in 0..24 {
                        let mid = (lo + hi) / 2.0;
                        if hit(mid) {
                            hi = mid;
                        } else {
                            lo = mid;
                        }
                    }
                    let (pre, kept) = prefix_arcs(&rounded, &arcs, lo);
                    (pre, Vec::new(), false, kept)
                }
            }
            RouteMode::HighlightCollisions => {
                let (proposal, arcs) = if radius > 0 {
                    round_corners(&proposal, radius, tol, &|_| true)
                } else {
                    (proposal, Vec::new())
                };
                let c = path_collisions(self.world(), self.cp, &style, &proposal);
                (proposal, c, true, arcs)
            }
            RouteMode::Walkaround => {
                let (p, r) = match hugged.take() {
                    Some(p) => (p, true),
                    None => walk(proposal),
                };
                let (p, arcs) = round_checked(p);
                (p, Vec::new(), r, arcs)
            }
            RouteMode::Shove => {
                // the rounded proposal is the pusher (shove takes any polyline)
                let (rounded, arcs) = if radius > 0 {
                    round_corners(&proposal, radius, tol, &|_| true)
                } else {
                    (proposal.clone(), Vec::new())
                };
                let sh = {
                    let _p = crate::prof::scope("shove");
                    shove(
                        self.world(),
                        self.cp,
                        &rounded,
                        // arcs bulge ≤ tol outside their chords: push with a slightly fatter head
                        if arcs.is_empty() {
                            style.width
                        } else {
                            style.width + 2 * tol
                        },
                        style.net,
                        style.layer,
                        self.settings.shove,
                    )
                };
                match sh {
                    Ok(r) => {
                        shoved = r;
                        (rounded, Vec::new(), true, arcs)
                    }
                    Err(e) => {
                        let limited = match self.settings.shove_fallback {
                            ShoveFallback::Limit if arcs.is_empty() => {
                                let _p = crate::prof::scope("limit_head");
                                self.limit_head(&style, &proposal, &[], &e)
                            }
                            // rounded head: limit it with its arcs (fatter, like the shove);
                            // if that finds nothing, try the sharp proposal
                            ShoveFallback::Limit => {
                                let fat = TrackStyle {
                                    width: style.width + 2 * tol,
                                    ..style
                                };
                                self.limit_head(&fat, &rounded, &arcs, &e)
                                    .or_else(|| self.limit_head(&style, &proposal, &[], &e))
                            }
                            ShoveFallback::Walkaround => None,
                        };
                        fallback = Some(e);
                        match limited {
                            Some((p, la, r)) => {
                                shoved = r;
                                (p, Vec::new(), false, la)
                            }
                            None => {
                                let (p, r) = walk(proposal);
                                let (p, arcs) = round_checked(p);
                                (p, Vec::new(), r, arcs)
                            }
                        }
                    }
                }
            }
        };
        let a = self.active.as_mut().unwrap();
        a.head = head;
        a.arcs = arcs;
        a.shoved = shoved;
        let _p = crate::prof::scope("preview");
        let mut pv = self.preview(reached, collisions);
        pv.shove_fallback = fallback;
        Ok(pv)
    }

    /// Shove-limit for the via of a layer change: if head + via at its end do not shove, cut
    /// the head back to the longest prefix whose end takes the via (first a collision bisection
    /// against locked copper, then ≤ 6 shove bisections), and
    /// keep that prefix and its shove. Heads with arc corners are left alone (the arcs would
    /// have to be re-cut).
    fn limit_for_via(&mut self) {
        let Some(a) = self.active.as_ref() else {
            return;
        };
        if a.head.len() < 2 {
            return;
        }
        let arcs = a.arcs.clone();
        let tol = crate::model::arc_tolerance();
        let width = if arcs.is_empty() {
            self.style(a).width
        } else {
            self.style(a).width + 2 * tol
        };
        // run 88: a via within `SNAP_MARGIN` of locked copper counts as blocked (the
        // bisections below stop at first contact; the file-grid snap must not take it under)
        let via_blocked_at = |p: Pt| {
            let via = Item {
                id: 0,
                net: a.net,
                shape: Shape::Via {
                    p,
                    diameter: self.settings.via_diameter,
                    layers: self.settings.via_layers,
                },
                locked: false,
            };
            self.world()
                .colliding(&via, &WithMargin(self.cp, crate::item::SNAP_MARGIN))
                .into_iter()
                .any(|id| self.world().get(id).is_some_and(|o| o.locked))
        };
        // cheap first cut: the last head position whose via clears copper that cannot give way
        let via_fixed_hit =
            |f: f64| via_blocked_at(*prefix_arcs(&a.head, &arcs, f).0.last().unwrap());
        let try_at = |f: f64| -> Option<(Vec<Pt>, Vec<ArcCorner>, ShoveResult)> {
            let (pre, kept) = if f >= 1.0 {
                (a.head.clone(), arcs.clone())
            } else {
                prefix_arcs(&a.head, &arcs, f)
            };
            if pre.len() < 2 {
                return None;
            }
            let at = *pre.last().unwrap();
            if via_blocked_at(at) {
                return None;
            }
            shove_head(
                self.world(),
                self.cp,
                &Head {
                    path: &pre,
                    width,
                    net: a.net,
                    layer: a.layer,
                    via: Some(ViaSpec {
                        at,
                        diameter: self.settings.via_diameter,
                        layers: self.settings.via_layers,
                    }),
                    exclude: &[],
                    anchored_end: false,
                    free_ends: false,
                    friendly: &[],
                    discs: &[],
                },
                self.settings.shove,
            )
            .ok()
            .map(|r| (pre, kept, r))
        };
        if try_at(1.0).is_some() {
            return;
        }
        let mut hi = 1.0;
        if via_fixed_hit(1.0) {
            let mut lo = 0.0;
            for _ in 0..14 {
                let mid = (lo + hi) / 2.0;
                if via_fixed_hit(mid) {
                    hi = mid;
                } else {
                    lo = mid;
                }
            }
            hi = lo;
        }
        if let Some((pre, kept, _)) = try_at(hi) {
            let a = self.active.as_mut().unwrap();
            a.head = pre;
            a.arcs = kept;
            return;
        }
        let (mut lo, mut best) = (0.0, None);
        for _ in 0..6 {
            let mid = (lo + hi) / 2.0;
            match try_at(mid) {
                Some(r) => {
                    lo = mid;
                    best = Some(r);
                }
                None => hi = mid,
            }
        }
        if let Some((pre, kept, _)) = best {
            let a = self.active.as_mut().unwrap();
            a.head = pre;
            a.arcs = kept;
        }
    }

    /// Longest prefix of `proposal` that shoves: first the last point before the head touches
    /// copper that cannot give way (cheap collision bisection), then shove there, bisecting down
    /// (≤ 5 shoves) if that still fails. `None` if not even a short prefix shoves.
    fn limit_head(
        &self,
        style: &TrackStyle,
        proposal: &[Pt],
        arcs: &[ArcCorner],
        err: &ShoveError,
    ) -> Option<(Vec<Pt>, Vec<ArcCorner>, ShoveResult)> {
        let blocker = match err {
            ShoveError::HitFixed(id) => Some(*id),
            _ => None,
        };
        let w = self.world();
        // run 88: the bisection stops the head within a nanometre of first contact – keep
        // `SNAP_MARGIN` from what stops it (a shorter prefix lies inside the longer one, so
        // every prefix the shove retries below keeps it too)
        let margin = WithMargin(self.cp, crate::item::SNAP_MARGIN);
        let fixed_hit = |f: f64| {
            let pre = prefix_arcs(proposal, arcs, f).0;
            path_collisions(w, &margin, style, &pre)
                .into_iter()
                .any(|id| Some(id) == blocker || w.get(id).is_some_and(|o| o.locked))
        };
        let mut hi = 1.0;
        if fixed_hit(1.0) {
            let mut lo = 0.0;
            for _ in 0..12 {
                let mid = (lo + hi) / 2.0;
                if fixed_hit(mid) {
                    hi = mid;
                } else {
                    lo = mid;
                }
            }
            hi = lo;
        }
        let try_at = |f: f64| -> Option<(Vec<Pt>, Vec<ArcCorner>, ShoveResult)> {
            let (pre, kept) = prefix_arcs(proposal, arcs, f);
            if pre.len() < 2 {
                return None;
            }
            shove(
                w,
                self.cp,
                &pre,
                style.width,
                style.net,
                style.layer,
                self.settings.shove,
            )
            .ok()
            .map(|r| (pre, kept, r))
        };
        if let Some(r) = try_at(hi) {
            return Some(r);
        }
        let (mut lo, mut best) = (0.0, None);
        for _ in 0..5 {
            let mid = (lo + hi) / 2.0;
            match try_at(mid) {
                Some(r) => {
                    lo = mid;
                    best = Some(r);
                }
                None => hi = mid,
            }
        }
        best
    }

    fn all_arcs(&self, a: &Active) -> Vec<NewArc> {
        let mut v = a.fixed_arcs.clone();
        v.extend(a.arcs.iter().map(|&arc| NewArc {
            arc,
            layer: a.layer,
            width: self.settings.width,
            net: a.net,
        }));
        v
    }

    fn head_items(&self, a: &Active) -> Vec<Item> {
        let st = self.style(a);
        a.head.windows(2).map(|w| st.segment(w[0], w[1])).collect()
    }

    fn preview(&self, reached: bool, collisions: Vec<ItemId>) -> Preview {
        let a = self.active.as_ref().unwrap();
        let mut items = a.fixed.clone();
        items.extend(self.head_items(a));
        // relative to the base board (like `commit`): copies shoved by fixed stretches that
        // the current head did not move again, plus the current shove
        let mut changed: Vec<Item> = a
            .done_added
            .iter()
            .filter(|(id, _)| !a.done_routed.contains(id) && !a.shoved.removed.contains(id))
            .map(|(_, it)| Item {
                id: 0,
                ..it.clone()
            })
            .collect();
        changed.extend(a.shoved.added.iter().cloned());
        let mut removed: Vec<ItemId> = a.done_removed.iter().copied().collect();
        removed.extend(
            a.shoved
                .removed
                .iter()
                .filter(|id| !a.done_added.contains_key(id))
                .copied(),
        );
        removed.sort_unstable();
        removed.dedup();
        let mut arcs = self.all_arcs(a);
        if self.settings.reround_arcs && !removed.is_empty() {
            // same re-rounding as `commit` (new copper in `modified` so it stays apart)
            let tx = Transaction {
                added: changed,
                removed,
                modified: items,
                arcs,
            };
            let r = reround_arcs(&tx, self.base, self.cp);
            (changed, removed, items, arcs) = (r.added, r.removed, r.modified, r.arcs);
        }
        Preview {
            items,
            collisions,
            changed,
            removed,
            shove_fallback: None,
            reached,
            arcs,
            shove: a.shoved.stats(),
            corners: head_corners(&a.head, &a.arcs)
                .into_iter()
                .map(|i| a.head[i])
                .collect(),
        }
    }

    /// Fix the current head, drop a via at its end and continue on `layer`.
    pub fn switch_layer(&mut self, layer: LayerId) -> Result<Preview, RouteError> {
        self.settle();
        if matches!(self.settings.mode, RouteMode::Shove | RouteMode::HugAndPush)
            && self.settings.shove_fallback == ShoveFallback::Limit
        {
            self.limit_for_via();
        }
        let a = self.active.as_ref().ok_or(RouteError::NotRouting)?;
        let at = *a.head.last().unwrap();
        let via = Item {
            id: 0,
            net: a.net,
            shape: Shape::Via {
                p: at,
                diameter: self.settings.via_diameter,
                layers: self.settings.via_layers,
            },
            locked: false,
        };
        let mut shoved = None;
        match self.settings.mode {
            RouteMode::HighlightCollisions => {}
            RouteMode::Walkaround | RouteMode::StopAtFirst => {
                if !self.world().is_clear(&via, self.cp) {
                    return Err(RouteError::ViaBlocked);
                }
            }
            // hug-and-push: the via pushes like in Shove mode (a via that fits as it is moves
            // nothing – the shove of a clean head is empty)
            RouteMode::Shove | RouteMode::HugAndPush => {
                // Re-shove head + via together (the via is wider than the track); a head
                // with arcs pushes fatter, like in `update`.
                let h = Head {
                    path: &a.head,
                    width: if a.arcs.is_empty() {
                        self.settings.width
                    } else {
                        self.settings.width + 2 * crate::model::arc_tolerance()
                    },
                    net: a.net,
                    layer: a.layer,
                    via: Some(ViaSpec {
                        at,
                        diameter: self.settings.via_diameter,
                        layers: self.settings.via_layers,
                    }),
                    exclude: &[],
                    anchored_end: false,
                    free_ends: false,
                    friendly: &[],
                    discs: &[],
                };
                shoved = Some(
                    shove_head(self.world(), self.cp, &h, self.settings.shove)
                        .map_err(|_| RouteError::ViaBlocked)?,
                );
            }
        }
        let head = self.head_items(a);
        let mut a = self.active.take().unwrap();
        if let Some(r) = shoved {
            a.shoved = r;
        }
        // Fix head + via + shoved chains into the working copy so the next stretch sees them.
        let mut work = self.work.take().unwrap_or_else(|| self.base.clone());
        for id in std::mem::take(&mut a.shoved.removed) {
            work.remove(id);
            if a.done_added.remove(&id).is_none() {
                a.done_removed.insert(id);
            }
        }
        let n_routed = head.len() + 1;
        // a head with arc corners is fixed fatter (arcs bulge ≤ tol outside their chords, the
        // export imports them widened): later stretches must keep clear of the real arcs
        let grow = if a.arcs.is_empty() {
            0
        } else {
            2 * crate::model::arc_tolerance()
        };
        for (k, it) in head
            .iter()
            .cloned()
            .chain(std::iter::once(via.clone()))
            .chain(std::mem::take(&mut a.shoved.added))
            .enumerate()
        {
            // routed copper of this session is fixed for later stretches: a shove must not
            // move the via the head starts from (or the legs before it)
            let mut wi = Item {
                id: 0,
                locked: it.locked || k < n_routed,
                ..it.clone()
            };
            if let (true, Shape::Track { width, .. }) = (k < head.len(), &mut wi.shape) {
                *width += grow;
            }
            let id = work.insert(wi);
            a.done_added.insert(id, it);
            if k < n_routed {
                a.done_routed.insert(id);
            }
        }
        self.work = Some(work);
        self.reset_search_cache();
        a.fixed.extend(head);
        a.fixed.push(via);
        let arcs = self.all_arcs(&a);
        a.fixed_arcs = arcs;
        a.arcs.clear();
        a.layer = layer;
        a.anchor = at;
        a.head = vec![at];
        a.shoved = ShoveResult::default();
        self.active = Some(a);
        Ok(self.preview(true, Vec::new()))
    }

    /// Finish routing with the head cut at `corner` (an index into [`Preview::corners`] of the
    /// last update): exactly the previewed copper up to that corner is committed – the stretches
    /// fixed by layer changes, then the head's pieces before the corner with their arcs; what
    /// lies behind the corner (the look-ahead segment) is not placed. The last corner is the
    /// whole head ([`Router::commit`]).
    ///
    /// The path to the corner is the previewed one, never a new route to that point. Shoved
    /// copper: when the previewed head moved other copper, the shove is computed again for the
    /// shorter head (copper pushed only by the part behind the corner stays where it is); if
    /// that shove fails the result is [`RouteError::PrefixBlocked`] and the session goes on as
    /// it was.
    pub fn commit_to(&mut self, corner: usize) -> Result<Transaction, RouteError> {
        self.settle();
        let a = self.active.as_ref().ok_or(RouteError::NotRouting)?;
        let cuts = head_corners(&a.head, &a.arcs);
        if corner >= cuts.len() {
            return Err(RouteError::NoSuchCorner);
        }
        if corner + 1 == cuts.len() {
            return self.commit_settled();
        }
        let pre: Vec<Pt> = a.head[..=cuts[corner]].to_vec();
        let kept: Vec<ArcCorner> = a
            .arcs
            .iter()
            .filter(|arc| arc_span(&pre, arc).is_some())
            .copied()
            .collect();
        let moved = !(a.shoved.removed.is_empty() && a.shoved.added.is_empty());
        let shoved = if moved && pre.len() >= 2 {
            let width = if kept.is_empty() {
                self.settings.width
            } else {
                self.settings.width + 2 * crate::model::arc_tolerance()
            };
            shove(
                self.world(),
                self.cp,
                &pre,
                width,
                a.net,
                a.layer,
                self.settings.shove,
            )
            .map_err(|_| RouteError::PrefixBlocked)?
        } else {
            ShoveResult::default()
        };
        let a = self.active.as_mut().unwrap();
        a.head = pre;
        a.arcs = kept;
        a.shoved = shoved;
        self.commit_settled()
    }

    /// Finish routing: one transaction relative to the board passed to [`Router::new`].
    pub fn commit(&mut self) -> Result<Transaction, RouteError> {
        self.settle();
        self.commit_settled()
    }

    fn commit_settled(&mut self) -> Result<Transaction, RouteError> {
        let mut a = self.active.take().ok_or(RouteError::NotRouting)?;
        self.committed_end = a.head.last().copied().filter(|_| a.head.len() >= 2);
        let head = self.head_items(&a);
        let arcs = self.all_arcs(&a);
        for id in std::mem::take(&mut a.shoved.removed) {
            if a.done_added.remove(&id).is_none() {
                a.done_removed.insert(id);
            }
        }
        let mut added: Vec<Item> = a
            .done_added
            .into_values()
            .map(|it| Item { id: 0, ..it })
            .collect();
        added.extend(head);
        added.extend(a.shoved.added);
        self.work = None;
        self.reset_search_cache();
        let tx = Transaction {
            added,
            removed: a.done_removed.into_iter().collect(),
            modified: Vec::new(),
            arcs,
        };
        Ok(if self.settings.reround_arcs {
            reround_arcs(&tx, self.base, self.cp)
        } else {
            tx
        })
    }

    /// R-Q-129: the point where the routed head of the last [`Router::commit`] / [`Router::commit_to`] ended – its
    /// own end, not the end of copper it shoved (those follow the head in the transaction) and also when its last
    /// corner is an arc that reaches the end. None: no commit yet, or the head was empty.
    pub fn committed_end(&self) -> Option<Pt> {
        self.committed_end
    }

    pub fn cancel(&mut self) {
        self.active = None;
        self.work = None;
        self.reset_search_cache();
        self.search_cache.get_mut().drop_pending();
        self.last_cursor = None;
    }

    /// Search raster cache statistics (hits, misses) of this router.
    pub fn search_cache_stats(&self) -> (usize, usize) {
        let c = self.search_cache.borrow();
        c.stats()
    }
}

/// Index range `[i, j]` of the chords of `arc` in `path` (`path[i]` its start, `path[j]` its
/// end).
fn arc_span(path: &[Pt], arc: &ArcCorner) -> Option<(usize, usize)> {
    let i = path.iter().position(|p| *p == arc.start)?;
    let j = i + path[i..].iter().position(|p| *p == arc.end)?;
    (j > i).then_some((i, j))
}

/// Indices into `head` where it may be cut: its first point, the end of every straight piece
/// (the start of an arc corner; a sharp corner – a vertex the path runs straight through is
/// none) and its last point.
pub(crate) fn head_corners(head: &[Pt], arcs: &[ArcCorner]) -> Vec<usize> {
    let n = head.len();
    let mut out = vec![0];
    if n < 2 {
        return out;
    }
    let spans: Vec<(usize, usize)> = arcs.iter().filter_map(|a| arc_span(head, a)).collect();
    // an arc right at the start belongs to the first piece
    let mut i = spans.iter().find(|(s, _)| *s == 0).map_or(1, |&(_, e)| e);
    while i + 1 < n {
        if let Some(&(s, e)) = spans.iter().find(|(s, _)| *s == i) {
            if *out.last().unwrap() != s {
                out.push(s);
            }
            i = e;
            continue;
        }
        // the tangent point behind an arc is no corner; nor is a vertex the path runs
        // straight through
        let after_arc = spans.iter().any(|(_, e)| *e == i);
        let (u, v) = (head[i] - head[i - 1], head[i + 1] - head[i]);
        let cross = u.x as i128 * v.y as i128 - u.y as i128 * v.x as i128;
        let dot = u.x as i128 * v.x as i128 + u.y as i128 * v.y as i128;
        if !after_arc && !(cross == 0 && dot > 0) {
            out.push(i);
        }
        i += 1;
    }
    if *out.last().unwrap() != n - 1 {
        out.push(n - 1);
    }
    out
}

/// [`prefix`] of a head that carries arc corners (as chords): the cut moves back to the start
/// of an arc it would split, and only the arcs wholly inside the prefix are returned.
pub(crate) fn prefix_arcs(path: &[Pt], arcs: &[ArcCorner], f: f64) -> (Vec<Pt>, Vec<ArcCorner>) {
    if arcs.is_empty() {
        return (prefix(path, f), Vec::new());
    }
    let total = crate::geom::path_length(path).max(1.0);
    let mut cut = total * f.clamp(0.0, 1.0);
    let spans: Vec<(f64, f64)> = arcs
        .iter()
        .map(|a| {
            (
                crate::geom::along_path(path, a.start),
                crate::geom::along_path(path, a.end),
            )
        })
        .collect();
    // arcs do not overlap; walking from the last one back handles a cut moved into an
    // earlier arc's span (cannot happen for disjoint spans, but stays correct)
    for &(s0, s1) in spans.iter().rev() {
        if cut > s0 && cut < s1 {
            cut = s0;
        }
    }
    let kept = arcs
        .iter()
        .zip(&spans)
        .filter(|(_, &(_, s1))| s1 <= cut + 1.0)
        .map(|(a, _)| *a)
        .collect();
    (prefix(path, cut / total), kept)
}

/// The first fraction `f` (by length) of a polyline.
pub(crate) fn prefix(path: &[Pt], f: f64) -> Vec<Pt> {
    let total = crate::geom::path_length(path);
    let mut left = total * f.clamp(0.0, 1.0);
    let mut out = vec![path[0]];
    for w in path.windows(2) {
        let l = w[0].dist(w[1]);
        if left >= l {
            out.push(w[1]);
            left -= l;
        } else {
            if left > 0.0 {
                out.push(crate::geom::lerp(w[0], w[1], left / l));
            }
            break;
        }
    }
    crate::geom::simplify(&mut out);
    out
}

#[cfg(test)]
mod prefix_tests {
    use super::*;

    #[test]
    fn prefix_arcs_never_splits_an_arc() {
        let r = 1_000_000;
        let path = vec![Pt::new(0, 0), Pt::new(10 * r, 0), Pt::new(10 * r, 10 * r)];
        let (p, arcs) = round_corners(&path, 2 * r, 1_000, &|_| true);
        assert_eq!(arcs.len(), 1);
        let total = crate::geom::path_length(&p);
        // cut in the middle of the arc → back to the arc start, arc dropped
        let s0 = crate::geom::along_path(&p, arcs[0].start);
        let s1 = crate::geom::along_path(&p, arcs[0].end);
        let (pre, kept) = prefix_arcs(&p, &arcs, (s0 + s1) / 2.0 / total);
        assert!(kept.is_empty());
        assert_eq!(*pre.last().unwrap(), arcs[0].start);
        // cut after the arc → arc kept
        let (pre, kept) = prefix_arcs(&p, &arcs, (s1 + 1000.0) / total);
        assert_eq!(kept, arcs);
        assert!(pre.contains(&arcs[0].end));
    }
}
