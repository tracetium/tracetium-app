//! Place › Interactive Differential Pair Routing: the session state and its per-frame step (moved out of `lib.rs`
//! unchanged – Q-042 step 1).
use super::{Frame, Outcome};
use crate::project::LoadedBoard;

/// State of Place › Interactive Differential Pair Routing on one board.
pub struct PairState {
    pub doc: String,
    pub world: tr_route::world::World,
    /// Start points (positive, negative), copper layer, pair id.
    pub start: Option<(tr_model::Point, tr_model::Point, u8, tr_model::DiffPairId)>,
    /// Preview of both members (start, end, width, copper layer).
    pub preview: Vec<(tr_model::Point, tr_model::Point, tr_model::Coord, u8)>,
    pub reached: bool,
    pub clean: bool,
    pub rev: u64,
    /// Wall times of the last preview updates (see [`super::FrameProf`]).
    pub prof: super::FrameProf,
    /// Look-ahead (key `1`) with a route of more than one piece: the part of `preview` a click places – both
    /// members cut side by side at the corner before the last leg (empty when the members cannot be cut there).
    /// The rest of `preview` is the look-ahead leg, drawn hollow. `None` = a click places the whole preview.
    pub placed_part: Option<Vec<super::Seg>>,
    /// Look-ahead mode as of the last frame (heads-up display).
    pub lookahead: bool,
    /// Why the last click placed nothing (heads-up display), until the next click or Esc.
    pub note: Option<&'static str>,
    /// The clicks of the route in progress, newest last (Backspace takes the last one back).
    pub placed: Vec<super::Placed<Start>>,
    /// The head starts with its diagonal piece (Space flips; kept until the tool is left).
    pub diagonal_first: bool,
    /// Corner style as of the last frame (heads-up display): arcs on, the centreline radius in use.
    pub arcs: bool,
    pub radius: tr_model::Coord,
    /// Member lengths (positive, negative) of the previewed pair, arcs counted by their arc length.
    pub lengths: Option<(f64, f64)>,
    /// Arc corners of the previewed members (both members together).
    pub arc_corners: usize,
    /// Width / gap chosen in Properties while the tool is paused, as of the last frame (heads-up display; Q-027).
    pub prefs: PairPrefs,
    /// Follow mode of the pair (Shift+F, Q-102): armed – the next click picks the object –, or the pair's centre
    /// line running along the picked contour.
    pub follow: Option<PairFollow>,
}

/// Follow mode of a pair route in progress (Q-102).
#[derive(Clone, Debug, PartialEq)]
pub enum PairFollow {
    Armed,
    On {
        follow: tr_route::follow::Follow,
        progress: Option<f64>,
    },
}

/// Corner style of Interactive Differential Pair Routing (Q-042 spec §5), kept with the placement defaults
/// (`placement.json`): 45° corners, or 45° corners rounded with concentric arcs of one centreline radius.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct PairPrefs {
    /// Shift+Space: the corners of the coupled part are rounded – the members get arcs around one centre.
    pub arcs: bool,
    /// Radius of the centreline arc (`,` / `.` change it); `None` = twice the pair's pitch (width + gap).
    pub arc_radius: Option<tr_model::Coord>,
    /// Member width / gap typed in Properties while the tool is paused by Tab (Q-027); `None` = the preferred value
    /// of the Differential Pairs Routing rule. A typed value is kept inside the rule's minimum … maximum.
    pub width: Option<tr_model::Coord>,
    pub gap: Option<tr_model::Coord>,
    /// What Shift+B chose last (Q-095): a rule value of the Differential Pairs Routing rule, or the typed values
    /// (User / `None`). Not stored: a new program run routes with the typed / preferred values.
    #[serde(skip)]
    pub pick: Option<super::RulePick>,
}

impl PairPrefs {
    /// The largest radius the keys and the Properties field accept.
    pub const MAX_RADIUS_MM: f64 = 100.0;
    /// The largest width / gap the Properties fields accept.
    pub const MAX_WIDTH_GAP_MM: f64 = 10.0;

    /// Width / gap of a pair routed with these preferences: the rule's preferred values (or the net's width rule
    /// and the board clearance without a pair rule, see [`tr_route::diffpair::PairStyle::from_rules`]), replaced by
    /// the typed width / gap kept inside the rule's minimum … maximum.
    pub fn style(
        &self,
        board: &tr_model::Board,
        pair: &tr_model::DiffPair,
        layer: u8,
    ) -> tr_route::diffpair::PairStyle {
        let mut st = tr_route::diffpair::PairStyle::from_rules(board, pair, layer);
        let rule = board.diff_pair_rule(pair).and_then(|r| match &r.kind {
            tr_model::rules::RuleKind::DiffPair { width, gap, .. } => Some((*width, *gap)),
            _ => None,
        });
        let fit = |v: tr_model::Coord, r: Option<tr_model::rules::Range3>| match r {
            Some(r) if r.min <= r.max => v.clamp(r.min, r.max),
            _ => v,
        };
        match (self.pick, rule) {
            // Shift+B on a rule value: the rule's Min / Preferred / Max of both
            (Some(p), Some((w, g))) if p != super::RulePick::User => {
                st.width = p.of(w, None);
                st.gap = p.of(g, None);
                return st;
            }
            // no pair rule: there is only one value of each (the preferred width, the clearance)
            (Some(p), None) if p != super::RulePick::User => return st,
            _ => {}
        }
        if let Some(w) = self.width.filter(|w| *w > 0) {
            st.width = fit(w, rule.map(|r| r.0));
        }
        if let Some(g) = self.gap.filter(|g| *g > 0) {
            st.gap = fit(g, rule.map(|r| r.1));
        }
        st
    }

    /// The pick Shift+B goes to next: Min → Preferred → Max → the typed width / gap → Min.
    pub fn next_pick(&self) -> super::RulePick {
        let typed = self.width.is_some() || self.gap.is_some();
        let now = self.pick.unwrap_or(if typed {
            super::RulePick::User
        } else {
            super::RulePick::Preferred
        });
        now.next(typed)
    }

    /// The smallest centreline radius of a pair of this style: the inside member's arc keeps a radius of half its
    /// width (below that tr-route leaves the corner sharp).
    pub fn min_radius(style: &tr_route::diffpair::PairStyle) -> tr_model::Coord {
        (style.pitch() + style.width) / 2 + tr_model::units::mm(0.001)
    }

    /// The centreline radius in use for a pair of this style (the stored value inside its limits).
    pub fn radius(&self, style: &tr_route::diffpair::PairStyle) -> tr_model::Coord {
        let max = tr_model::units::mm(Self::MAX_RADIUS_MM);
        self.arc_radius
            .unwrap_or(2 * style.pitch())
            .clamp(Self::min_radius(style), max)
    }

    /// The radius after `steps` presses of `.` (positive, +10 % each) or `,` (negative, −10 % each), rounded to
    /// 1 µm and kept inside the limits.
    pub fn stepped(&self, style: &tr_route::diffpair::PairStyle, steps: i32) -> tr_model::Coord {
        let um = tr_model::units::mm(0.001);
        let f = if steps >= 0 { 1.1f64 } else { 0.9f64 }.powi(steps.abs());
        let v = (self.radius(style) as f64 * f / um as f64).round() as tr_model::Coord * um;
        v.clamp(
            Self::min_radius(style),
            tr_model::units::mm(Self::MAX_RADIUS_MM),
        )
    }

    /// Name of the corner style (heads-up display, Messages, Properties).
    pub fn label(&self) -> &'static str {
        if self.arcs {
            "45° with arcs"
        } else {
            "45°"
        }
    }
}

/// Where a pair starts: the members' points (positive, negative), copper layer, pair.
pub type Start = (tr_model::Point, tr_model::Point, u8, tr_model::DiffPairId);

/// Heads-up text when a look-ahead click cannot end both members side by side at the corner.
pub const CANNOT_PLACE: &str =
    "Cannot place here: the pair up to the corner does not fit on its own – move the cursor on";

/// One frame of Place › Interactive Differential Pair Routing on board `doc`: a click on a pad of a pair net starts
/// both members, the coupled pair follows the cursor, `*` / Ctrl+Shift+wheel drops a via pair, a click fixes the pair
/// (one undo step), Esc / right-click drops the route, a second Esc leaves the tool.
pub(crate) fn frame(
    slot: &mut Option<PairState>,
    doc: &str,
    lb: &mut LoadedBoard,
    f: &Frame,
) -> Outcome {
    let (click, esc, cursor, layer, tol, layer_wheel) =
        (f.click, f.esc, f.cursor, f.layer, f.tol, f.layer_wheel);
    let mut out = Outcome::default();
    // paused by Tab (Q-010): Properties shows the tool, clicks do nothing
    if slot.as_ref().is_none_or(|t| t.doc != doc) {
        *slot = Some(PairState {
            doc: doc.to_string(),
            world: tr_route::model::import(lb.board()),
            start: None,
            preview: Vec::new(),
            reached: false,
            clean: false,
            rev: lb.ed.revision,
            prof: super::FrameProf::default(),
            placed_part: None,
            lookahead: false,
            note: None,
            placed: Vec::new(),
            diagonal_first: false,
            arcs: false,
            radius: 0,
            lengths: None,
            arc_corners: 0,
            prefs: f.pair,
            follow: None,
        });
    }
    if let Some(ps) = slot.as_mut() {
        ps.prefs = f.pair;
    }
    if let Some(ps) = slot.as_mut().filter(|t| t.rev != lb.ed.revision) {
        // another edit, undo or redo: the clicks of this route are no longer the editor's last steps
        ps.world = tr_route::model::import(lb.board());
        ps.rev = lb.ed.revision;
        ps.placed.clear();
    }
    let ps = slot.as_mut().expect("session");
    ps.lookahead = f.lookahead;
    ps.arcs = f.pair.arcs;
    if f.flip && ps.start.is_some() {
        // Space: the head starts with its other piece (straight ↔ diagonal)
        ps.diagonal_first = !ps.diagonal_first;
        out.messages.push(format!(
            "Interactive Differential Pair Routing: the pair starts {}",
            if ps.diagonal_first {
                "with its diagonal piece"
            } else {
                "with its straight piece"
            }
        ));
    }
    // Q-102 follow mode of the pair: Shift+F arms it on a route in progress or leaves it; Backspace leaves it
    let mut back = f.back;
    if f.toggle_follow {
        if ps.follow.take().is_some() {
            out.messages.push(
                "Interactive Differential Pair Routing: follow mode left – nothing placed".into(),
            );
        } else if ps.start.is_some() {
            ps.follow = Some(PairFollow::Armed);
            out.messages.push(
                "Interactive Differential Pair Routing: follow mode – click the object the pair shall run along (Backspace: back to normal routing)"
                    .into(),
            );
        } else {
            out.messages.push(
                "Interactive Differential Pair Routing: follow mode needs a route in progress – click a pad of the pair first"
                    .into(),
            );
        }
    }
    if back && ps.follow.is_some() {
        ps.follow = None;
        back = false;
        ps.preview.clear();
        ps.placed_part = None;
        out.messages.push(
            "Interactive Differential Pair Routing: follow mode left – nothing placed".into(),
        );
    }
    if back && ps.start.is_some() {
        match super::step_back(&mut ps.placed, lb) {
            Some(p) => {
                ps.start = Some(p.start);
                ps.world = tr_route::model::import(lb.board());
                ps.rev = lb.ed.revision;
                ps.preview.clear();
                ps.lengths = None;
                ps.arc_corners = 0;
                ps.placed_part = None;
                ps.note = None;
                out.messages.push(
                    "Interactive Differential Pair Routing: the last placed piece is back in the preview"
                        .into(),
                );
            }
            None => out.messages.push(
                "Interactive Differential Pair Routing: nothing placed in this route to take back"
                    .into(),
            ),
        }
    }
    let li = match layer {
        tr_model::Layer::Copper(i) => i,
        _ => 0,
    };
    if let (true, Some(start), Some(c)) = (ps.follow.is_some(), ps.start, cursor) {
        follow_frame(ps, lb, f, start, c, &mut out);
    } else if let (Some((sp, sn, sl, dpid)), Some(c)) = (ps.start, cursor) {
        let board = lb.board();
        let dp = board.diff_pairs().get(dpid).cloned();
        if let Some(dp) = dp {
            let style = f.pair.style(board, &dp, sl);
            // corner style (spec §5): `,` / `.` change the centreline radius of the arc corners, Shift+Space
            // switches them on (the application keeps both in the placement defaults)
            let mut prefs = f.pair;
            if f.radius_steps != 0 {
                let v = prefs.stepped(&style, f.radius_steps);
                prefs.arc_radius = Some(v);
                out.pair_radius = Some(v);
                out.messages.push(format!(
                    "Interactive Differential Pair Routing: arc radius {:.3} mm{}",
                    tr_model::units::to_mm(v),
                    if prefs.arcs {
                        ""
                    } else {
                        " (used by the corner style 45° with arcs – Shift+Space)"
                    }
                ));
            }
            ps.radius = prefs.radius(&style);
            // ONE settings value for the rules, the router, the via pair and the export (they cannot drift apart)
            let mut set =
                tr_route::model::PairSessionSettings::from_rules(board, Some(dp.positive));
            set.arc_radius = if prefs.arcs { ps.radius } else { 0 };
            let rules =
                tr_route::model::BoardRules::for_pair_session(board, &ps.world, &set, &style);
            let mut r = tr_route::diffpair::PairRouter::new(&ps.world, &rules, style);
            r.apply(&set);
            r.corner = tr_route::line::CornerMode::Mitred45 {
                diagonal_first: ps.diagonal_first,
            };
            r.start(sp, sn);
            let segs = |items: &[tr_route::item::Item]| -> Vec<super::Seg> {
                items
                    .iter()
                    .filter_map(|it| match it.shape {
                        tr_route::item::Shape::Track { a, b, width, layer } => {
                            Some((a, b, width, layer))
                        }
                        _ => None,
                    })
                    .collect()
            };
            // look-ahead: the corner a click cuts at and the pair cut there (None = it cannot be cut)
            let mut arc_corners = 0;
            let updated = r.update(c).map(|route| {
                arc_corners = route.arcs_p.len() + route.arcs_n.len();
                super::look_cut(f.lookahead, route.corners().len())
                    .map(|k| (k, route.cut_at(&style, k)))
            });
            let cut = updated.as_ref().and_then(|u| u.as_ref().map(|(k, _)| *k));
            ps.placed_part = updated.as_ref().and_then(|u| {
                u.as_ref().map(|(_, part)| {
                    part.as_ref()
                        .map(|p| segs(&p.items(&style)))
                        .unwrap_or_default()
                })
            });
            if updated.is_some() {
                let pv = r.preview();
                ps.reached = pv.reached;
                ps.clean = pv.clean;
                ps.preview = segs(&pv.items);
                ps.lengths = Some(pv.lengths);
                ps.arc_corners = arc_corners;
            }
            // '*' (RefEDA: next signal layer): a via pair at the members' ends, routing goes on
            // on the next copper layer (fixed like a click)
            let star = f.star;
            let ncu = board.copper_count().max(1);
            let step = if star { 1 } else { layer_wheel.signum() };
            let next_layer = ((sl as i64 + step).rem_euclid(ncu as i64)) as _;
            let star = star || layer_wheel != 0;
            let via_tx = if star && ncu > 1 && ps.clean {
                r.switch_layer(next_layer, set.via()).ok().map(|pv| {
                    // the fixed leg + via pair as one transaction (tr-route's commit needs a
                    // routed next leg; the preview holds exactly the fixed copper)
                    let mut added = pv.items;
                    added.extend(pv.changed);
                    tr_route::router::Transaction {
                        added,
                        removed: pv.removed,
                        arcs: pv.arcs,
                        ..Default::default()
                    }
                })
            } else {
                None
            };
            let switched = via_tx.is_some();
            if star && !switched {
                out.messages.push(
                    "Interactive Differential Pair Routing: no room for the via pair here".into(),
                );
            }
            if click || switched {
                // a layer change fixes the whole pair (the vias sit at its end); a look-ahead click the
                // previewed pair up to the corner before the last leg – the route goes on from the members' ends
                let cut = cut.filter(|_| !switched);
                let cut_ends = cut.and_then(|k| r.ends_at(k).ok());
                let tx = match (via_tx, cut) {
                    (Some(tx), _) => Some(tx),
                    (None, Some(k)) => r.commit_to(k).ok(),
                    (None, None) => r.commit(),
                };
                ps.note = (cut.is_some() && tx.is_none()).then_some(CANNOT_PLACE);
                match tx {
                                        Some(tx) => {
                                            let mut edit = set.to_model_edit(&tx, &ps.world);
                                            super::snap_route_edit(&mut edit);
                                            let blocked = edit
                                                .removed
                                                .iter()
                                                .any(|id| lb.ed.deletable(&[*id]).is_empty());
                                            // the members' ends: routing continues from there
                                            let ends: Vec<(tr_model::Point, Option<tr_model::NetId>)> = edit
                                                .added
                                                .iter()
                                                .filter_map(|a| match a {
                                                    tr_route::model::NewCopper::Track { end, net, .. } => {
                                                        Some((*end, *net))
                                                    }
                                                    _ => None,
                                                })
                                                .collect();
                                            if blocked {
                                                out.messages.push(
                                                    "Interactive Differential Pair Routing: the shove would move objects the board editor cannot replace yet – not applied".into(),
                                                );
                                            } else if !edit.added.is_empty() {
                                                lb.ed.edit_with("Interactive Differential Pair Routing", |b| {
                                                    tr_route::model::apply(&edit, b);
                                                });
                                                ps.world = tr_route::model::import(lb.board());
                                                ps.rev = lb.ed.revision;
                                                let via_of = |net| {
                                                    edit.added.iter().rev().find_map(|a| match a {
                                                        tr_route::model::NewCopper::Via { position, net: n, .. }
                                                            if *n == Some(net) =>
                                                        {
                                                            Some(*position)
                                                        }
                                                        _ => None,
                                                    })
                                                };
                                                // after '*' the pair continues from the via pair on the next layer;
                                                // a look-ahead click goes on from the members' ends at the corner
                                                // (side by side); any other click ends the route (tr-route sessions
                                                // start from two points – the skewed member ends of a fixed pair are
                                                // no clean new start)
                                                let _ = &ends;
                                                let before = (sp, sn, sl, dpid);
                                                ps.start = match (switched, via_of(dp.positive), via_of(dp.negative)) {
                                                    (true, Some(p), Some(n)) => {
                                                        out.layer = Some(next_layer);
                                                        Some((p, n, next_layer, dpid))
                                                    }
                                                    _ => cut_ends.map(|(p, n)| {
                                                        (super::snap_point(p), super::snap_point(n), sl, dpid)
                                                    }),
                                                };
                                                if ps.start.is_some() {
                                                    ps.placed.push(super::Placed {
                                                        start: before,
                                                        rev: lb.ed.revision,
                                                        routed: 0,
                                                    });
                                                } else {
                                                    ps.placed.clear();
                                                }
                                                ps.preview.clear();
 ps.lengths = None;
 ps.arc_corners = 0;
                                                ps.placed_part = None;
                                            }
                                        }
                                        None if cut.is_some() => out.messages.push(format!(
                                            "Interactive Differential Pair Routing: {}",
                                            CANNOT_PLACE.to_lowercase()
                                        )),
                                        None => out.messages.push(
                                            "Interactive Differential Pair Routing: the pair is not clean here (clearance / member gap) – move the cursor".into(),
                                        ),
                                    }
            }
        }
    } else if click {
        let raw = f.raw;
        let board = lb.board();
        let pad =
            raw.and_then(|p| tr_render::board_pick::pad_at(board, p, tol, Some(layer)).cloned());
        let pair = pad
            .as_ref()
            .and_then(|p| p.net)
            .and_then(|n| board.diff_pair_of(n).cloned());
        match (pad, pair) {
                                (Some(pad), Some(dp)) => {
                                    let mine = pad.net.unwrap();
                                    let other = if mine == dp.positive { dp.negative } else { dp.positive };
                                    let d2 = |a: tr_model::Point, b: tr_model::Point| {
                                        let dx = (a.x - b.x) as f64;
                                        let dy = (a.y - b.y) as f64;
                                        dx * dx + dy * dy
                                    };
                                    let partner = board
                                        .pads()
                                        .iter()
                                        .filter(|q| q.net == Some(other))
                                        .min_by(|a, b| {
                                            d2(a.position, pad.position)
                                                .total_cmp(&d2(b.position, pad.position))
                                        })
                                        .map(|q| q.position);
                                    match partner {
                                        Some(q) => {
                                            let (p, n) = if mine == dp.positive {
                                                (pad.position, q)
                                            } else {
                                                (q, pad.position)
                                            };
                                            ps.start = Some((p, n, li, dp.id));
                                            ps.preview.clear();
 ps.lengths = None;
 ps.arc_corners = 0;
                                            ps.placed_part = None;
                                            ps.placed.clear();
                                            ps.note = None;
                                        }
                                        None => out.messages.push(format!(
                                            "Interactive Differential Pair Routing: no pad of the partner net of pair {}",
                                            dp.name
                                        )),
                                    }
                                }
                                (Some(_), None) => out.messages.push(
                                    "Interactive Differential Pair Routing: this pad's net is not part of a differential pair".into(),
                                ),
                                _ => out.messages.push(
                                    "Interactive Differential Pair Routing: click a pad of a differential pair net".into(),
                                ),
                            }
    }
    if esc {
        if ps.start.is_some() {
            ps.start = None;
            ps.follow = None;
            ps.preview.clear();
            ps.lengths = None;
            ps.arc_corners = 0;
            ps.placed_part = None;
            ps.placed.clear();
            ps.note = None;
        } else {
            *slot = None;
            out.leave = true;
        }
    }
    out
}

/// One frame of the pair's follow mode (Q-102, spec §2 P8). Armed: a click picks the object under the pointer (a
/// track, pad or via of another net, or the board edge) – nothing is placed. On: the pair's centre line runs from the
/// middle of the members' ends to the contour at clearance + half the pair's span and along it to the point beside the
/// cursor; the members are that line offset to both sides. A click places both members (ONE undo step), follow mode
/// ends and the pair goes on from the members' ends.
fn follow_frame(
    ps: &mut PairState,
    lb: &mut LoadedBoard,
    f: &Frame,
    start: Start,
    c: tr_model::Point,
    out: &mut Outcome,
) {
    let (sp, sn, sl, dpid) = start;
    let board = lb.board();
    let Some(dp) = board.diff_pairs().get(dpid).cloned() else {
        ps.follow = None;
        return;
    };
    let style = f.pair.style(board, &dp, sl);
    let (np, nn) = (
        tr_route::item::net_of(Some(dp.positive)),
        tr_route::item::net_of(Some(dp.negative)),
    );
    // the pair's own copper is not in the way of its centre line (its start pads are 1 pitch apart)
    let mut world = ps.world.clone();
    let own: Vec<tr_route::item::ItemId> = world
        .iter()
        .filter(|it| it.net == np || it.net == nn)
        .map(|it| it.id)
        .collect();
    for id in own {
        world.remove(id);
    }
    let centre_style = tr_route::walkaround::TrackStyle {
        width: style.fat_width(),
        layer: sl,
        net: np,
    };
    let anchor = tr_model::Point::new((sp.x + sn.x).div_euclid(2), (sp.y + sn.y).div_euclid(2));
    let rules = tr_route::model::BoardRules::with_overrides(board, &ps.world);
    match ps.follow.take() {
        None => {}
        Some(PairFollow::Armed) => {
            ps.preview.clear();
            ps.placed_part = None;
            ps.follow = Some(PairFollow::Armed);
            if f.click {
                let p = f.raw.unwrap_or(c);
                let bb = tr_route::geom::BBox::of_points(p, p).inflate(f.tol.max(1));
                let target = world
                    .query_bbox(&bb)
                    .into_iter()
                    .filter_map(|id| world.get(id))
                    .filter(|it| it.on_layer(sl) && !it.ignores_tracks())
                    .map(|it| (it.core_dist_point(p) - it.half_width() as f64, it.id))
                    .filter(|(d, _)| *d <= f.tol as f64)
                    .min_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)))
                    .map(|(_, id)| id);
                match target.and_then(|id| {
                    tr_route::follow::pick(&world, &rules, &centre_style, id, anchor)
                }) {
                    Some(follow) => {
                        out.messages.push(
                            "Interactive Differential Pair Routing: following the picked contour – a click places the pair, Backspace leaves follow mode"
                                .into(),
                        );
                        ps.follow = Some(PairFollow::On {
                            follow,
                            progress: None,
                        });
                    }
                    None => out.messages.push(
                        "Interactive Differential Pair Routing: nothing to follow here – click a track, pad or via of another net, or the board edge"
                            .into(),
                    ),
                }
            }
        }
        Some(PairFollow::On { follow, progress }) => {
            let h = tr_route::follow::head(
                &world,
                &rules,
                &centre_style,
                tr_route::line::CornerMode::Mitred45 {
                    diagonal_first: ps.diagonal_first,
                },
                anchor,
                &follow,
                c,
                progress,
            );
            let off = style.member_offset();
            // the members: the centre line offset to both sides, each joined to its start point – where the start
            // points are not side by side across the line (a pair leaving its pads), the first one or two offset
            // corners are skipped so the joins do not cross
            let mut members = None;
            let mut fits = false;
            if h.path.len() >= 2 {
                let left = tr_route::diffpair::offset_path(&h.path, off);
                let right = tr_route::diffpair::offset_path(&h.path, -off);
                if left.len() >= 2 && right.len() >= 2 {
                    use tr_route::geom::PtExt;
                    let p_left = left[0].dist(sp) + right[0].dist(sn)
                        <= left[0].dist(sn) + right[0].dist(sp);
                    let (l, r) = if p_left { (left, right) } else { (right, left) };
                    for skip in 0..l.len().min(r.len()).min(3) {
                        let mut a = vec![sp];
                        a.extend(l[skip..].iter().copied().filter(|q| *q != sp));
                        let mut b = vec![sn];
                        b.extend(r[skip..].iter().copied().filter(|q| *q != sn));
                        if a.len() < 2 || b.len() < 2 {
                            continue;
                        }
                        let ok =
                            tr_route::glosspair::members_fit(&ps.world, &rules, &style, &a, &b);
                        if ok || members.is_none() {
                            members = Some((a, b));
                            fits = ok;
                        }
                        if ok {
                            break;
                        }
                    }
                }
            }
            ps.preview = members
                .as_ref()
                .map(|(a, b)| {
                    a.windows(2)
                        .map(|w| (w[0], w[1], style.width, sl))
                        .chain(b.windows(2).map(|w| (w[0], w[1], style.width, sl)))
                        .collect()
                })
                .unwrap_or_default();
            ps.placed_part = None;
            ps.reached = h.reached && fits;
            ps.clean = fits;
            let place = f.click && fits;
            if f.click && !fits {
                out.messages.push(
                    "Interactive Differential Pair Routing: the pair does not fit along the contour here – move the cursor"
                        .into(),
                );
            }
            let Some((a, b)) = members.filter(|_| place) else {
                ps.follow = Some(PairFollow::On {
                    follow,
                    progress: h.progress,
                });
                return;
            };
            let seg = |net: tr_route::item::NetId, w: &[tr_model::Point]| tr_route::item::Item {
                id: 0,
                net,
                shape: tr_route::item::Shape::Track {
                    a: w[0],
                    b: w[1],
                    width: style.width,
                    layer: sl,
                },
                locked: false,
            };
            let tx = tr_route::router::Transaction {
                added: a
                    .windows(2)
                    .map(|w| seg(np, w))
                    .chain(b.windows(2).map(|w| seg(nn, w)))
                    .collect(),
                ..Default::default()
            };
            let mut edit = tr_route::model::to_model_edit(&tx, &ps.world, 0);
            super::snap_route_edit(&mut edit);
            lb.ed
                .edit_with("Interactive Differential Pair Routing", |bb| {
                    tr_route::model::apply(&edit, bb);
                });
            ps.world = tr_route::model::import(lb.board());
            ps.rev = lb.ed.revision;
            let (ep, en) = (
                super::snap_point(*a.last().unwrap()),
                super::snap_point(*b.last().unwrap()),
            );
            ps.placed.push(super::Placed {
                start,
                rev: lb.ed.revision,
                routed: 0,
            });
            ps.start = Some((ep, en, sl, dpid));
            ps.preview.clear();
            let len = tr_route::geom::path_length(&a);
            out.messages.push(format!(
                "Interactive Differential Pair Routing: the pair placed along the contour ({:.3} mm) – normal routing goes on",
                tr_model::units::to_mm(len.round() as tr_model::Coord)
            ));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::PairPrefs;
    use tr_model::units::mm;
    use tr_model::{BoardBuilder, Range3, RuleKind, Scope};

    /// Q-027: a typed width / gap replaces the rule's preferred value inside the rule's minimum … maximum.
    #[test]
    fn typed_width_and_gap_stay_inside_the_pair_rule() {
        let mut b = BoardBuilder::new(2, mm(1.6));
        let (p, n) = (b.net("USB_P"), b.net("USB_N"));
        b.add_diff_pair("USB", p, n);
        let r = |min, pref, max| Range3 {
            min: mm(min),
            preferred: mm(pref),
            max: mm(max),
        };
        b.add_rule(
            "DP",
            1,
            Scope::DiffPair("USB".into()),
            Scope::All,
            RuleKind::DiffPair {
                width: r(0.1, 0.2, 0.3),
                gap: r(0.1, 0.15, 0.25),
                max_uncoupled: 0,
            },
        );
        let board = b.build();
        let dp = board.diff_pairs().iter().next().unwrap().clone();
        let st = |w: Option<f64>, g: Option<f64>| {
            let prefs = PairPrefs {
                width: w.map(mm),
                gap: g.map(mm),
                ..PairPrefs::default()
            };
            let s = prefs.style(&board, &dp, 0);
            (s.width, s.gap)
        };
        assert_eq!(st(None, None), (mm(0.2), mm(0.15)), "From Rule");
        assert_eq!(st(Some(0.25), Some(0.12)), (mm(0.25), mm(0.12)));
        assert_eq!(st(Some(0.05), Some(1.0)), (mm(0.1), mm(0.25)), "clamped");
        assert_eq!(st(Some(0.29), None), (mm(0.29), mm(0.15)));
    }
}
