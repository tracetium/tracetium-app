//! Interactive board sessions that work through the router (tr-route): routing a net, routing a differential
//! pair, length tuning (Q-042 spec §2, step 1 – the three sessions that existed, moved here without a change of
//! behaviour; drag, look-ahead, pair arcs and pair / skew tuning follow).
//!
//! Common frame: a session keeps the tr-route `World` imported at the editor revision it last saw (re-imported
//! after any other edit, undo or redo), the board canvas hands it one [`Frame`] per frame, [`BoardSession::frame`]
//! steps it – preview while the cursor moves, ONE tr-edit transaction (= one undo step) per commit, Esc / right-click
//! drops the route, a second Esc leaves the tool – and returns an [`Outcome`]. Every preview update's wall time
//! goes into the session's [`FrameProf`] (the budget of spec §7 is read from there).

pub mod autotune;
pub mod blocking;
pub mod budget;
pub mod drag;
pub mod gloss;
pub mod hud;
pub mod keys;
pub mod matched;
pub mod pair;
pub mod single;
pub mod smdstub;
pub mod tune;

pub use autotune::{AutoMode, AutoReport, AutoRow, AutoTarget, AutoTunePrefs, AutoTuneWindow};
pub use drag::{DragMode, DragPrefs, DragState, HuggingStyle, VertexAction};
pub use gloss::{gloss_selected, retrace_selected, GlossPrefs, GlossReport, SetWidth};
pub use matched::{matched_groups, MatchState, MatchedGroupRows, MatchedRow, MatchedWindow};
pub use pair::{PairFollow, PairPrefs, PairState};
pub use single::{FollowState, RouteCorner, RoutePrefs, RouteSession, RouteUiMode};
pub use tune::{
    target_from_rules, RuleTarget, TargetMode, TuneKind, TuneNumbers, TunePattern, TunePrefs,
    TuneState,
};

use crate::project::LoadedBoard;

pub use tr_model::units::{FILE_UNIT_KICAD, FILE_UNIT_REFEDA};

/// Tell the placement and router helpers which file grid the board being edited has (see [`snap_route_edit`]):
/// [`tr_model::units::set_file_unit`].
pub fn set_file_unit(unit: i64) {
    tr_model::units::set_file_unit(unit);
}

/// Tell every helper that puts values "on the file grid" which file the work is on: a KiCad board (or sheet / project)
/// stores whole nanometres, everything else the 1e-4 mil of a PcbDoc. `None` = no document: the PcbDoc grid. The
/// window sets it at the start of every frame for the active document – menu commands, keys and the Properties panel
/// work on that one – and around the drawing of every document tab for the document drawn (Q-115).
pub fn set_file_unit_for(doc: Option<&str>) {
    set_file_unit(match doc {
        Some(d) if crate::kicad::kicad_ext(d).is_some() => FILE_UNIT_KICAD,
        _ => FILE_UNIT_REFEDA,
    });
}

/// A length (or one coordinate) on the length grid of the file being worked on ([`set_file_unit_for`]): 1e-4 mil for
/// a PcbDoc – its writer refuses anything else –, 1 nm for a KiCad board, where 105 mm stays 105 mm instead of the
/// nearest 1e-4 mil (105.000001 in the file). The ONE function of the window for "onto the file grid" (Q-115).
pub fn file_len(v: i64) -> i64 {
    on_file_grid(v)
}

/// A length on the grid of the board's file.
pub(crate) fn on_file_grid(v: i64) -> i64 {
    tr_model::units::file_len(v)
}

/// Put a router edit onto the file's own coordinate grid: the router works in nm, a PcbDoc stores 1e-4 mil and its
/// writer refuses values it cannot store exactly (self-check) – every point moves by < 1.3 nm. A KiCad board stores
/// nanometres ([`set_file_unit`]): there the values stay what the router gave.
pub fn snap_route_edit(edit: &mut tr_route::model::ModelEdit) {
    let g = on_file_grid;
    let gp = |p: &mut tr_model::Point| *p = tr_model::Point::new(g(p.x), g(p.y));
    for c in &mut edit.added {
        match c {
            tr_route::model::NewCopper::Track {
                start, end, width, ..
            } => {
                gp(start);
                gp(end);
                *width = g(*width);
            }
            tr_route::model::NewCopper::Via {
                position,
                diameter,
                hole,
                ..
            } => {
                gp(position);
                *diameter = g(*diameter);
                *hole = g(*hole);
            }
            tr_route::model::NewCopper::Arc {
                center,
                radius,
                width,
                ..
            } => {
                gp(center);
                *radius = g(*radius);
                *width = g(*width);
            }
        }
    }
}

/// A point on the file's own coordinate grid (as [`snap_route_edit`] puts the copper there).
pub fn snap_point(p: tr_model::Point) -> tr_model::Point {
    tr_model::Point::new(on_file_grid(p.x), on_file_grid(p.y))
}

/// Which value of a rule's Min / Preferred / Max a routing key chose (Q-095: `3` width, `4` via size, Shift+B
/// pair width / gap), or the value typed in the panel / Properties.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RulePick {
    Min,
    Preferred,
    Max,
    /// The value typed in the routing panel / Properties.
    User,
}

impl RulePick {
    /// Name in the heads-up display and Messages.
    pub fn label(self) -> &'static str {
        match self {
            RulePick::Min => "Min",
            RulePick::Preferred => "Preferred",
            RulePick::Max => "Max",
            RulePick::User => "User",
        }
    }

    /// The pick after this one in the cycle Min → Preferred → Max → User → Min; User only when a typed value
    /// exists.
    pub fn next(self, has_user: bool) -> RulePick {
        match self {
            RulePick::Min => RulePick::Preferred,
            RulePick::Preferred => RulePick::Max,
            RulePick::Max if has_user => RulePick::User,
            RulePick::Max | RulePick::User => RulePick::Min,
        }
    }

    /// The value of this pick in a rule range (`user` for User; the preferred value when nothing was typed).
    pub fn of(self, r: tr_model::rules::Range3, user: Option<tr_model::Coord>) -> tr_model::Coord {
        match self {
            RulePick::Min => r.min,
            RulePick::Preferred => r.preferred,
            RulePick::Max => r.max,
            RulePick::User => user.unwrap_or(r.preferred),
        }
    }
}

/// A previewed segment: start, end, width, copper layer.
pub type Seg = (tr_model::Point, tr_model::Point, tr_model::Coord, u8);

/// The corner a look-ahead click cuts the previewed route at: the one before the last piece. `None` when look-ahead
/// is off or the route is one piece (then a click places all of it).
pub fn look_cut(lookahead: bool, corners: usize) -> Option<usize> {
    (lookahead && corners >= 3).then(|| corners - 2)
}

/// For every segment of a previewed head: it lies behind corner `cut` of `corners` (path order) – the look-ahead
/// piece, with the arc that leads into it.
pub fn ahead_flags(segs: &[Seg], corners: &[tr_model::Point], cut: Option<usize>) -> Vec<bool> {
    let Some(k) = cut.filter(|k| *k + 1 < corners.len()) else {
        return vec![false; segs.len()];
    };
    let mut seen = 0;
    segs.iter()
        .map(|s| {
            let ahead = seen >= k;
            if seen < k && corners[seen + 1] == s.1 {
                seen += 1;
            }
            ahead
        })
        .collect()
}

/// A previewed segment as an outline (screen coordinates): the two long edges and a round end – the look-ahead
/// piece, which a click does not place.
pub fn hollow_segment(
    painter: &egui::Painter,
    a: egui::Pos2,
    b: egui::Pos2,
    width: f32,
    colour: egui::Color32,
) {
    let d = b - a;
    let len = d.length();
    let half = (width / 2.0).max(1.0);
    let stroke = egui::Stroke::new(1.0, colour);
    if len < 0.5 {
        return;
    }
    let n = egui::vec2(-d.y, d.x) / len * half;
    painter.line_segment([a + n, b + n], stroke);
    painter.line_segment([a - n, b - n], stroke);
    painter.circle_stroke(b, half, stroke);
}

/// A previewed segment the next click places (Q-042 spec §2: proposed copper hatched in the layer colour): a pale
/// body in the layer colour with slanted stripes across it.
pub fn hatched_segment(
    painter: &egui::Painter,
    a: egui::Pos2,
    b: egui::Pos2,
    width: f32,
    colour: egui::Color32,
) {
    let w = width.max(1.0);
    painter.line_segment([a, b], egui::Stroke::new(w, colour.gamma_multiply(0.35)));
    let d = b - a;
    let len = d.length();
    if len < 0.5 || w < 4.0 {
        // too thin to show stripes: a plain line of the colour
        painter.line_segment([a, b], egui::Stroke::new(w.min(2.0), colour));
        return;
    }
    let u = d / len;
    let n = egui::vec2(-u.y, u.x) * (w / 2.0);
    let step = 6.0f32;
    // each stripe runs across the body from one edge to the other, slanted by half the width
    let shift = w / 2.0;
    let mut t = 0.0f32;
    let stroke = egui::Stroke::new(1.0, colour);
    while t + shift <= len {
        painter.line_segment([a + u * t + n, a + u * (t + shift) - n], stroke);
        t += step;
    }
    painter.line_segment([a + n, b + n], stroke);
    painter.line_segment([a - n, b - n], stroke);
}

/// Clearance boundaries (Ctrl+W while routing, Q-042 spec §2 / Q-095): around every obstacle of the routed net within
/// 5 mm of `cursor` on copper layer `layer`, the outline of the obstacle grown by the clearance the rules ask between
/// it and a track of `net` – the band the new copper's edge may not enter. Tracks and vias get their exact outline;
/// pads, pour copper and other areas (the router's convex pieces) their exact outline grown by the clearance, the
/// pieces merged into one outline per area (Q-125; it was the octagonal hull). `to_screen` maps board to screen coordinates. Returns how many
/// boundaries were drawn.
#[allow(clippy::too_many_arguments)]
pub fn clearance_boundaries(
    painter: &egui::Painter,
    to_screen: &dyn Fn(tr_model::Point) -> egui::Pos2,
    scale: f32,
    world: &tr_route::world::World,
    rules: &dyn tr_route::item::ClearanceProvider,
    net: Option<tr_model::NetId>,
    layer: u8,
    width: tr_model::Coord,
    cursor: tr_model::Point,
) -> usize {
    use tr_route::item::{Item, Shape};
    let reach = tr_model::units::mm(5.0);
    let bb = tr_route::geom::BBox::of_points(
        tr_model::Point::new(cursor.x - reach, cursor.y - reach),
        tr_model::Point::new(cursor.x + reach, cursor.y + reach),
    );
    let probe = Item {
        id: 0,
        net: tr_route::item::net_of(net),
        shape: Shape::Track {
            a: cursor,
            b: cursor,
            width,
            layer,
        },
        locked: false,
    };
    let stroke = egui::Stroke::new(1.0, egui::Color32::from_rgb(255, 120, 200));
    let mut drawn = 0;
    let from = engine_place(cursor);
    let mut areas: tr_geom::boolean::Shapes = Vec::new();
    for id in world.query_bbox(&bb) {
        let Some(it) = world.get(id) else {
            continue;
        };
        if !it.on_layer(layer) {
            continue;
        }
        let clr = rules.clearance(&probe, it);
        if clr <= 0 {
            continue;
        }
        let px = |c: tr_model::Coord| c as f32 * scale;
        match &it.shape {
            Shape::Track { a, b, width: w, .. } => {
                let r = px(w / 2 + clr);
                let (sa, sb) = (to_screen(*a), to_screen(*b));
                let d = sb - sa;
                let len = d.length();
                if len > 0.5 {
                    let n = egui::vec2(-d.y, d.x) / len * r;
                    painter.line_segment([sa + n, sb + n], stroke);
                    painter.line_segment([sa - n, sb - n], stroke);
                }
                painter.circle_stroke(sa, r, stroke);
                painter.circle_stroke(sb, r, stroke);
            }
            Shape::Via { p, diameter, .. } => {
                painter.circle_stroke(to_screen(*p), px(diameter / 2 + clr), stroke);
            }
            Shape::Poly { pts, r, .. } => {
                // exact: the convex piece with its rounding grown by the clearance; merged below
                let tol = tr_model::units::um(1.0).max((0.5 / scale.max(1e-9)) as tr_model::Coord);
                let ring = tr_geom::boolean::convex_round(&ccw(pts), (r + clr) as f64, tol, false);
                match near_ring(ring, from) {
                    Ok(r) if r.len() >= 3 => areas.push(vec![r]),
                    Ok(_) => {}
                    Err(r) => {
                        let pts = r.iter().chain(r.first()).map(|p| to_screen(*p));
                        painter.add(egui::Shape::line(pts.collect(), stroke));
                    }
                }
            }
        }
        drawn += 1;
    }
    // the pieces of one area (a pour split into convex pieces, overlapping pads) give one outline
    for shape in tr_geom::boolean::union_all(std::iter::once(&areas)) {
        for ring in shape {
            let mut pts: Vec<egui::Pos2> = ring
                .iter()
                .map(|q| to_screen(tr_geom::boolean::pt(*q) + from))
                .collect();
            if let Some(f) = pts.first().copied() {
                pts.push(f);
            }
            painter.add(egui::Shape::line(pts, stroke));
        }
    }
    drawn
}

/// `cursor` on the 1 nm grid of the polygon engine: the outlines beside it are merged relative to this point, so they
/// can lie anywhere.
fn engine_place(cursor: tr_model::Point) -> tr_model::Point {
    let snap = |v: tr_model::Coord| v - v.rem_euclid(tr_geom::boolean::GRID);
    tr_model::Point::new(snap(cursor.x), snap(cursor.y))
}

/// `ring` seen from `from`, for the polygon engine; the ring itself when it is too large for it (it is drawn alone).
fn near_ring(
    ring: Vec<tr_model::Point>,
    from: tr_model::Point,
) -> Result<Vec<tr_geom::boolean::IP>, Vec<tr_model::Point>> {
    let mut bb = tr_model::Rect::EMPTY;
    for p in &ring {
        bb.include(*p - from);
    }
    if tr_geom::reach::in_reach(bb) {
        let near = ring.iter().map(|p| tr_geom::boolean::ip(*p - from));
        Ok(near.collect())
    } else {
        Err(ring)
    }
}

/// `pts` counter-clockwise (the convex pieces' orientation is not promised).
fn ccw(pts: &[tr_model::Point]) -> Vec<tr_model::Point> {
    let n = pts.len();
    let a2: f64 = (0..n)
        .map(|i| {
            let (p, q) = (pts[i], pts[(i + 1) % n]);
            p.x as f64 * q.y as f64 - q.x as f64 * p.y as f64
        })
        .sum();
    let mut v = pts.to_vec();
    if a2 < 0.0 {
        v.reverse();
    }
    v
}

/// The outline (board coordinates) of the exact clearance boundary of the area items of `world` within 5 mm of
/// `cursor` on `layer` (see [`clearance_boundaries`]): the rings of the merged grown pieces, for tests.
#[allow(clippy::too_many_arguments)]
pub fn area_boundaries(
    world: &tr_route::world::World,
    rules: &dyn tr_route::item::ClearanceProvider,
    net: Option<tr_model::NetId>,
    layer: u8,
    width: tr_model::Coord,
    cursor: tr_model::Point,
) -> Vec<Vec<tr_model::Point>> {
    use tr_route::item::{Item, Shape};
    let reach = tr_model::units::mm(5.0);
    let bb = tr_route::geom::BBox::of_points(
        tr_model::Point::new(cursor.x - reach, cursor.y - reach),
        tr_model::Point::new(cursor.x + reach, cursor.y + reach),
    );
    let probe = Item {
        id: 0,
        net: tr_route::item::net_of(net),
        shape: Shape::Track {
            a: cursor,
            b: cursor,
            width,
            layer,
        },
        locked: false,
    };
    let from = engine_place(cursor);
    let mut alone = Vec::new();
    let mut areas: tr_geom::boolean::Shapes = Vec::new();
    for id in world.query_bbox(&bb) {
        let Some(it) = world.get(id) else {
            continue;
        };
        let clr = rules.clearance(&probe, it);
        if !it.on_layer(layer) || clr <= 0 {
            continue;
        }
        if let Shape::Poly { pts, r, .. } = &it.shape {
            let ring = tr_geom::boolean::convex_round(
                &ccw(pts),
                (r + clr) as f64,
                tr_model::units::um(1.0),
                false,
            );
            match near_ring(ring, from) {
                Ok(r) if r.len() >= 3 => areas.push(vec![r]),
                Ok(_) => {}
                Err(r) => alone.push(r),
            }
        }
    }
    tr_geom::boolean::union_all(std::iter::once(&areas))
        .into_iter()
        .flatten()
        .map(|ring| {
            let at = |q| tr_geom::boolean::pt(q) + from;
            ring.into_iter().map(at).collect()
        })
        .chain(alone)
        .collect()
}

/// A lock mark at `at` (screen): where locked copper stopped a push (Q-042 spec §2, Q-095) – a small padlock, body and
/// shackle, in a warning colour on a dark outline so it reads on every layer colour.
pub fn lock_glyph(painter: &egui::Painter, at: egui::Pos2) {
    let gold = egui::Color32::from_rgb(255, 196, 0);
    let dark = egui::Color32::from_rgb(30, 30, 30);
    let body = egui::Rect::from_center_size(at + egui::vec2(0.0, 3.0), egui::vec2(12.0, 9.0));
    // shackle: an arch over the body
    let pts: Vec<egui::Pos2> = (0..=12)
        .map(|k| {
            let a = std::f32::consts::PI * (k as f32 / 12.0);
            at + egui::vec2(-4.0 * a.cos(), -1.5 - 5.0 * a.sin())
        })
        .collect();
    let mut shackle = vec![at + egui::vec2(-4.0, 0.0)];
    shackle.extend(pts);
    shackle.push(at + egui::vec2(4.0, 0.0));
    painter.add(egui::Shape::line(
        shackle.clone(),
        egui::Stroke::new(3.5, dark),
    ));
    painter.add(egui::Shape::line(shackle, egui::Stroke::new(2.0, gold)));
    painter.rect_filled(body.expand(1.0), 2.0, dark);
    painter.rect_filled(body, 1.5, gold);
    painter.circle_filled(body.center(), 1.3, dark);
}

/// One click of a route in progress, for Backspace: where the head started before the click, the editor revision
/// right after it and the length placed before it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Placed<S> {
    pub start: S,
    pub rev: u64,
    pub routed: tr_model::Coord,
}

/// Backspace in a route: undo the last click of this route when nothing else changed the board since (the top of
/// `placed` is the editor's last step). Returns the click taken back; the entry below it now names the current
/// revision.
pub fn step_back<S: Copy>(placed: &mut Vec<Placed<S>>, lb: &mut LoadedBoard) -> Option<Placed<S>> {
    let top = *placed.last().filter(|p| p.rev == lb.ed.revision)?;
    if !lb.ed.undo() {
        return None;
    }
    placed.pop();
    if let Some(prev) = placed.last_mut() {
        prev.rev = lb.ed.revision;
    }
    Some(top)
}

/// What the board canvas hands a session every frame.
#[derive(Debug, Clone, Copy)]
pub struct Frame {
    /// Cursor on the board, snapped to the editor grid; `None` = the pointer is not over the board.
    pub cursor: Option<tr_model::Point>,
    /// The same, not snapped (picking pads and tracks).
    pub raw: Option<tr_model::Point>,
    /// Left click this frame (never while the tool is paused by Tab).
    pub click: bool,
    /// Esc or right-click this frame.
    pub esc: bool,
    /// `*` typed this frame (next signal layer).
    pub star: bool,
    /// Ctrl+Shift+wheel steps this frame (+1 = next layer, −1 = previous).
    pub layer_wheel: i64,
    /// The board's current layer (a copper layer; top when another kind is current).
    pub layer: tr_model::Layer,
    /// Pick tolerance in board units (4 px).
    pub tol: i64,
    /// Shift+R this frame: next routing mode.
    pub next_mode: bool,
    /// Shift+Space this frame: next corner style.
    pub next_corner: bool,
    /// Shift+H this frame: show / hide the heads-up display.
    pub toggle_hud: bool,
    /// Shift+F1 this frame: show / hide the list of shortcuts.
    pub shortcuts: bool,
    /// `1` this frame: look-ahead mode on / off (never while a text field has the keyboard).
    pub toggle_lookahead: bool,
    /// Look-ahead mode (the application's placement default; set by the board canvas after [`Frame::read`]).
    pub lookahead: bool,
    /// Shift+D this frame: automatic loop removal on / off.
    pub toggle_loops: bool,
    /// Shift+F this frame: follow mode on / off.
    pub toggle_follow: bool,
    /// Backspace this frame: take the last placed piece back (never while a text field has the keyboard).
    pub back: bool,
    /// Space this frame (pair routing): the head starts with its other piece (never while a text field has the
    /// keyboard).
    pub flip: bool,
    /// `.` (+) / `,` (−) this frame (pair routing): steps of 10 % of the arc radius, two per press with Shift.
    pub radius_steps: i32,
    /// Corner style of pair routing (the application's placement default; set by the board canvas after
    /// [`Frame::read`]).
    pub pair: PairPrefs,
    /// Interactive routing preferences (which conflict modes Shift+R visits; the application's placement default,
    /// set by the board canvas after [`Frame::read`]).
    pub routing: RoutePrefs,
    /// Tuning: `.` (+) / `,` (−) steps of the largest bump height, `4` / `3` of the space, `2` / `1` of the miter
    /// (never while a text field has the keyboard).
    pub amp_steps: i32,
    pub space_steps: i32,
    pub miter_steps: i32,
    /// Shift+G this frame (tuning): show / hide the length gauge.
    pub toggle_gauge: bool,
    /// `3` / `4` this frame (routing): next track width / via size of the rules (never while typing).
    pub width_next: bool,
    pub via_next: bool,
    /// Shift+B this frame (pair routing): next width / gap of the pair rule.
    pub pair_next: bool,
    /// Ctrl+W this frame (routing): clearance boundaries on / off.
    pub toggle_boundary: bool,
}

impl Frame {
    /// A frame with the pointer at `at` on the board and nothing pressed (callers set `click` / `esc` / `star`).
    pub fn at(at: tr_model::Point, layer: tr_model::Layer, tol: i64) -> Frame {
        Frame {
            cursor: Some(at),
            raw: Some(at),
            click: false,
            esc: false,
            star: false,
            layer_wheel: 0,
            layer,
            tol,
            next_mode: false,
            next_corner: false,
            toggle_hud: false,
            shortcuts: false,
            toggle_lookahead: false,
            lookahead: false,
            toggle_loops: false,
            toggle_follow: false,
            back: false,
            flip: false,
            radius_steps: 0,
            pair: PairPrefs::default(),
            routing: RoutePrefs::default(),
            amp_steps: 0,
            space_steps: 0,
            miter_steps: 0,
            toggle_gauge: false,
            width_next: false,
            via_next: false,
            pair_next: false,
            toggle_boundary: false,
        }
    }

    /// The frame of the board canvas for a session of `kind`: its pointer state plus the session keys of this
    /// frame, read through the ONE shortcut table ([`keys::SHORTCUTS`]).
    #[allow(clippy::too_many_arguments)]
    pub fn read(
        ui: &egui::Ui,
        kind: SessionKind,
        cursor: Option<tr_model::Point>,
        raw: Option<tr_model::Point>,
        click: bool,
        esc: bool,
        layer_wheel: i64,
        layer: tr_model::Layer,
        tol: i64,
    ) -> Frame {
        let cmds = ui.input(|i| keys::pressed(i, kind));
        let has = |c: keys::Command| cmds.contains(&c);
        // plain keys that a text field (Properties while paused) also takes
        let typing = ui.ctx().egui_wants_keyboard_input();
        Frame {
            cursor,
            raw,
            click,
            esc,
            star: has(keys::Command::NextLayer),
            layer_wheel,
            layer,
            tol,
            next_mode: has(keys::Command::NextMode),
            // (the tuning commands' corner key is plain Space – not while typing)
            next_corner: has(keys::Command::NextCorner)
                && !(typing
                    && matches!(
                        kind,
                        SessionKind::Tune | SessionKind::PairTune | SessionKind::SkewTune
                    )),
            toggle_hud: has(keys::Command::ToggleHud),
            shortcuts: has(keys::Command::Shortcuts),
            toggle_lookahead: !typing && has(keys::Command::ToggleLookAhead),
            lookahead: false,
            toggle_loops: has(keys::Command::ToggleLoops),
            toggle_follow: has(keys::Command::ToggleFollow),
            back: !typing && has(keys::Command::StepBack),
            flip: !typing && has(keys::Command::FlipStart),
            radius_steps: if typing {
                0
            } else {
                let per_press = if ui.input(|i| i.modifiers.shift) {
                    2
                } else {
                    1
                };
                per_press
                    * (i32::from(has(keys::Command::RadiusUp))
                        - i32::from(has(keys::Command::RadiusDown)))
            },
            pair: PairPrefs::default(),
            routing: RoutePrefs::default(),
            amp_steps: if typing {
                0
            } else {
                i32::from(has(keys::Command::AmplitudeUp))
                    - i32::from(has(keys::Command::AmplitudeDown))
            },
            space_steps: if typing {
                0
            } else {
                i32::from(has(keys::Command::SpaceUp)) - i32::from(has(keys::Command::SpaceDown))
            },
            miter_steps: if typing {
                0
            } else {
                i32::from(has(keys::Command::MiterUp)) - i32::from(has(keys::Command::MiterDown))
            },
            toggle_gauge: has(keys::Command::Gauge),
            width_next: !typing && has(keys::Command::WidthNext),
            via_next: !typing && has(keys::Command::ViaNext),
            pair_next: !typing && has(keys::Command::PairWidthGapNext),
            toggle_boundary: has(keys::Command::ClearanceBoundary),
        }
    }
}

/// What a session frame asks of the application.
#[derive(Debug, Default)]
pub struct Outcome {
    /// Lines for the Messages panel, in order.
    pub messages: Vec<String>,
    /// The tool ends (second Esc); the session is already dropped.
    pub leave: bool,
    /// `*` / the layer wheel took the route to this copper layer (a via is placed): the view's current layer
    /// follows, like the layer tab clicked by hand.
    pub layer: Option<u8>,
    /// Pair routing: the arc radius `,` / `.` chose – the application keeps it in the placement defaults.
    pub pair_radius: Option<tr_model::Coord>,
    /// The preview stopped at the engine's effort cap: the canvas asks for another frame at the same cursor.
    pub unsettled: bool,
    /// Wall time of this frame when it was a timed preview update (the application adds it to its
    /// [`PreviewTimes`]).
    pub timed: Option<std::time::Duration>,
}

/// Wall times of a session's last preview updates (a ring of [`FrameProf::CAPACITY`]), in microseconds.
#[derive(Debug, Clone, Default)]
pub struct FrameProf {
    micros: std::collections::VecDeque<u32>,
}

impl FrameProf {
    /// How many updates are remembered.
    pub const CAPACITY: usize = 600;

    pub fn record(&mut self, d: std::time::Duration) {
        if self.micros.len() == Self::CAPACITY {
            self.micros.pop_front();
        }
        self.micros
            .push_back(u32::try_from(d.as_micros()).unwrap_or(u32::MAX));
    }

    /// Take over the updates of `other` (oldest first), up to `limit` remembered ones in all.
    pub fn merge(&mut self, other: &FrameProf, limit: usize) {
        for m in &other.micros {
            if self.micros.len() >= limit.min(Self::CAPACITY) {
                break;
            }
            self.micros.push_back(*m);
        }
    }

    /// Number of remembered updates.
    pub fn len(&self) -> usize {
        self.micros.len()
    }

    pub fn is_empty(&self) -> bool {
        self.micros.is_empty()
    }

    /// The `q` quantile (0 … 1, nearest rank) of the remembered updates in milliseconds; `None` without one.
    pub fn quantile_ms(&self, q: f64) -> Option<f64> {
        if self.micros.is_empty() {
            return None;
        }
        let mut v: Vec<u32> = self.micros.iter().copied().collect();
        v.sort_unstable();
        let rank = (q.clamp(0.0, 1.0) * v.len() as f64).ceil() as usize;
        Some(f64::from(v[rank.clamp(1, v.len()) - 1]) / 1000.0)
    }

    /// The newest remembered update.
    pub fn last(&self) -> Option<std::time::Duration> {
        self.micros
            .back()
            .map(|m| std::time::Duration::from_micros(u64::from(*m)))
    }

    /// Median, 95th percentile and maximum in milliseconds.
    pub fn summary_ms(&self) -> Option<(f64, f64, f64)> {
        Some((
            self.quantile_ms(0.5)?,
            self.quantile_ms(0.95)?,
            self.quantile_ms(1.0)?,
        ))
    }
}

/// The preview updates of every router session of this program run, per session kind (each the last
/// [`FrameProf::CAPACITY`]). The sessions keep their own [`FrameProf`] only while they live; this record outlives them,
/// so a finished ui-script can report what the installed program measured (Q-042 spec §7).
#[derive(Debug, Clone, Default)]
pub struct PreviewTimes {
    by_kind: std::collections::BTreeMap<&'static str, FrameProf>,
}

impl PreviewTimes {
    pub fn record(&mut self, kind: SessionKind, d: std::time::Duration) {
        self.by_kind.entry(kind.key()).or_default().record(d);
    }

    /// The updates of one kind.
    pub fn of(&self, kind: SessionKind) -> Option<&FrameProf> {
        self.by_kind.get(kind.key())
    }

    /// `{"<kind>":{"updates":n,"p50_ms":…,"p95_ms":…,"max_ms":…},…}` – kinds without an update are left out.
    pub fn to_json(&self) -> String {
        let rows: Vec<String> = self
            .by_kind
            .iter()
            .filter_map(|(k, p)| {
                let (p50, p95, max) = p.summary_ms()?;
                Some(format!(
                    "{k:?}:{{\"updates\":{},\"p50_ms\":{p50:.3},\"p95_ms\":{p95:.3},\"max_ms\":{max:.3}}}",
                    p.len()
                ))
            })
            .collect();
        format!("{{{}}}", rows.join(","))
    }
}

/// Which session a tool runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SessionKind {
    Route,
    PairRoute,
    Tune,
    /// Interactive Differential Pair Length Tuning.
    PairTune,
    /// Interactive Pair Skew Tuning.
    SkewTune,
    /// Dragging routed copper ([`drag`]; a press-drag gesture, not a tool).
    Drag,
}

impl SessionKind {
    /// Short name in reports ([`PreviewTimes`]).
    pub fn key(self) -> &'static str {
        match self {
            SessionKind::Route => "route",
            SessionKind::PairRoute => "pair_route",
            SessionKind::Tune => "tune",
            SessionKind::PairTune => "pair_tune",
            SessionKind::SkewTune => "skew_tune",
            SessionKind::Drag => "drag",
        }
    }

    /// The command's name as the menus and Messages show it.
    pub fn command_name(self) -> &'static str {
        match self {
            SessionKind::Route => "Interactive Routing",
            SessionKind::PairRoute => "Interactive Differential Pair Routing",
            SessionKind::Tune => TuneKind::Net.name(),
            SessionKind::PairTune => TuneKind::Pair.name(),
            SessionKind::SkewTune => TuneKind::Skew.name(),
            SessionKind::Drag => "Drag",
        }
    }
}

/// The session of the active routing tool (its slot in the application: `None` until the tool's first frame on a
/// board, dropped when the tool is left with Esc).
pub enum BoardSession<'a> {
    Route(&'a mut Option<RouteSession>),
    PairRoute(&'a mut Option<PairState>),
    /// The three tuning commands share one slot; the tool says which one runs, the pattern / target preferences
    /// are the application's placement defaults.
    Tune(&'a mut Option<TuneState>, &'a mut TunePrefs, TuneKind),
}

impl BoardSession<'_> {
    pub fn kind(&self) -> SessionKind {
        match self {
            BoardSession::Route(_) => SessionKind::Route,
            BoardSession::PairRoute(_) => SessionKind::PairRoute,
            BoardSession::Tune(_, _, TuneKind::Net) => SessionKind::Tune,
            BoardSession::Tune(_, _, TuneKind::Pair) => SessionKind::PairTune,
            BoardSession::Tune(_, _, TuneKind::Skew) => SessionKind::SkewTune,
        }
    }

    /// Pair routing: the pair in progress and its copper layer.
    pub fn pair_start(&self) -> Option<(tr_model::DiffPairId, u8)> {
        match self {
            BoardSession::PairRoute(s) => s.as_ref().and_then(|x| x.start).map(|st| (st.3, st.2)),
            _ => None,
        }
    }

    /// Whether a route / pick is in progress (the next frame with a cursor updates a preview).
    fn started(&self) -> bool {
        match self {
            BoardSession::Route(s) => s.as_ref().is_some_and(|x| x.start.is_some()),
            BoardSession::PairRoute(s) => s.as_ref().is_some_and(|x| x.start.is_some()),
            BoardSession::Tune(s, ..) => s.as_ref().is_some_and(|x| x.start.is_some()),
        }
    }

    /// The heads-up lines of the session as it is now (see [`hud`]); empty before the tool's first frame.
    pub fn hud_lines(&self, board: &tr_model::Board, active_layer: u8) -> Vec<String> {
        match self {
            BoardSession::Route(s) => s
                .as_ref()
                .map(|x| hud::route_lines(x, board, active_layer))
                .unwrap_or_default(),
            BoardSession::PairRoute(s) => s
                .as_ref()
                .map(|x| hud::pair_lines(x, board))
                .unwrap_or_default(),
            BoardSession::Tune(s, prefs, _) => s
                .as_ref()
                .map(|x| hud::tune_lines(x, prefs))
                .unwrap_or_default(),
        }
    }

    fn prof_mut(&mut self) -> Option<&mut FrameProf> {
        match self {
            BoardSession::Route(s) => s.as_mut().map(|x| &mut x.prof),
            BoardSession::PairRoute(s) => s.as_mut().map(|x| &mut x.prof),
            BoardSession::Tune(s, ..) => s.as_mut().map(|x| &mut x.prof),
        }
    }

    /// One frame of the session on board `doc`. A frame that only updated the preview (a route in progress, the
    /// pointer over the board, no click and no layer change) is timed into the session's [`FrameProf`]; commits are
    /// not (they re-import the router world – outside the preview budget).
    pub fn frame(&mut self, doc: &str, lb: &mut LoadedBoard, f: &Frame) -> Outcome {
        let preview_only = self.started()
            && f.cursor.is_some()
            && !(f.click || f.esc || f.star || f.layer_wheel != 0 || f.back);
        let t0 = std::time::Instant::now();
        let out = match self {
            BoardSession::Route(s) => single::frame(s, doc, lb, f),
            BoardSession::PairRoute(s) => pair::frame(s, doc, lb, f),
            BoardSession::Tune(s, prefs, kind) => tune::frame(s, *kind, prefs, doc, lb, f),
        };
        let mut out = out;
        if preview_only {
            let d = t0.elapsed();
            if let Some(p) = self.prof_mut() {
                p.record(d);
                out.timed = Some(d);
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    /// Q-125: an area made of two convex pieces (a pour split by the router) gets ONE exact boundary: every point of it
    /// lies the clearance away from the area (the corners round, not the octagonal hull).
    #[test]
    fn area_boundaries_are_exact_and_merged() {
        use tr_model::units::mm;
        use tr_route::item::{ConstClearance, Item, NetId, Shape};
        let mut w = tr_route::world::World::new(mm(1.0));
        let p = |x: f64, y: f64| tr_model::Point::new(mm(x), mm(y));
        let piece = |pts: Vec<tr_model::Point>| Item {
            id: 0,
            net: NetId(7),
            shape: Shape::Poly {
                pts,
                r: 0,
                layer: 0,
            },
            locked: false,
        };
        // a 4 mm × 2 mm rectangle in two squares (one clockwise)
        w.insert(piece(vec![
            p(0.0, 0.0),
            p(2.0, 0.0),
            p(2.0, 2.0),
            p(0.0, 2.0),
        ]));
        w.insert(piece(vec![
            p(2.0, 0.0),
            p(2.0, 2.0),
            p(4.0, 2.0),
            p(4.0, 0.0),
        ]));
        let clr = mm(0.5);
        let rings = super::area_boundaries(&w, &ConstClearance(clr), None, 0, mm(0.2), p(2.0, 1.0));
        assert_eq!(rings.len(), 1, "one merged outline: {rings:?}");
        // distance of a point to the rectangle
        let dist = |q: tr_model::Point| {
            let dx = (mm(0.0) - q.x).max(q.x - mm(4.0)).max(0) as f64;
            let dy = (mm(0.0) - q.y).max(q.y - mm(2.0)).max(0) as f64;
            dx.hypot(dy)
        };
        for q in &rings[0] {
            let d = dist(*q);
            assert!(
                (d - clr as f64).abs() <= tr_model::units::um(1.5) as f64,
                "{q:?} at {d} not {clr}"
            );
        }
        // the corners are arcs: points between the axis directions exist round the corner (4, 2)
        assert!(rings[0].iter().any(|q| q.x > mm(4.1) && q.y > mm(2.1)));
    }

    /// The same area 3 m from the origin, beyond the range of the polygon engine, has the same boundary.
    #[test]
    fn area_boundaries_do_not_depend_on_the_place() {
        use tr_model::units::mm;
        use tr_route::item::{ConstClearance, Item, NetId, Shape};
        let rings = |from: tr_model::Point, side: f64| {
            let mut w = tr_route::world::World::new(mm(1.0));
            let p = |x: f64, y: f64| from + tr_model::Point::new(mm(x), mm(y));
            for x in [0.0, 2.0] {
                w.insert(Item {
                    id: 0,
                    net: NetId(7),
                    shape: Shape::Poly {
                        pts: vec![p(x, 0.0), p(x + side, 0.0), p(x + side, 2.0), p(x, 2.0)],
                        r: 0,
                        layer: 0,
                    },
                    locked: false,
                });
            }
            let clr = ConstClearance(mm(0.5));
            let mut r = super::area_boundaries(&w, &clr, None, 0, mm(0.2), p(2.0, 1.0));
            r.iter_mut().flatten().for_each(|q| *q = *q - from);
            r
        };
        let here = rings(tr_model::Point::ORIGIN, 2.0);
        assert_eq!(here.len(), 1);
        assert_eq!(
            rings(tr_model::Point::new(mm(3000.0), mm(-3000.0)), 2.0),
            here
        );
        // an area wider than the range is drawn alone, not left out
        assert_eq!(rings(tr_model::Point::ORIGIN, 2500.0).len(), 2);
    }

    use super::FrameProf;
    use std::time::Duration;

    #[test]
    fn frame_prof_keeps_the_last_600_updates_and_gives_quantiles() {
        let mut p = FrameProf::default();
        assert!(p.is_empty());
        assert_eq!(p.summary_ms(), None);
        for ms in 1..=100u64 {
            p.record(Duration::from_millis(ms));
        }
        assert_eq!(p.len(), 100);
        assert_eq!(p.summary_ms(), Some((50.0, 95.0, 100.0)));
        // the ring drops the oldest
        for _ in 0..FrameProf::CAPACITY {
            p.record(Duration::from_micros(250));
        }
        assert_eq!(p.len(), FrameProf::CAPACITY);
        assert_eq!(p.summary_ms(), Some((0.25, 0.25, 0.25)));
        assert_eq!(p.last(), Some(Duration::from_micros(250)));
        // merge: oldest first, never more than the limit
        let mut q = FrameProf::default();
        q.record(Duration::from_millis(3));
        q.merge(&p, 5);
        assert_eq!(q.len(), 5);
        assert_eq!(q.summary_ms(), Some((0.25, 3.0, 3.0)));
    }

    #[test]
    fn rule_picks_cycle_min_preferred_max_and_the_typed_value() {
        use super::RulePick;
        let r = tr_model::rules::Range3 {
            min: 10,
            preferred: 20,
            max: 30,
        };
        assert_eq!(RulePick::Min.next(false), RulePick::Preferred);
        assert_eq!(RulePick::Preferred.next(false), RulePick::Max);
        assert_eq!(RulePick::Max.next(false), RulePick::Min);
        assert_eq!(RulePick::Max.next(true), RulePick::User);
        assert_eq!(RulePick::User.next(true), RulePick::Min);
        assert_eq!(RulePick::Min.of(r, Some(25)), 10);
        assert_eq!(RulePick::Max.of(r, Some(25)), 30);
        assert_eq!(RulePick::User.of(r, Some(25)), 25);
        assert_eq!(RulePick::User.of(r, None), 20);
    }

    #[test]
    fn preview_times_outlive_the_sessions_and_report_per_kind() {
        use super::{PreviewTimes, SessionKind};
        let mut t = PreviewTimes::default();
        assert_eq!(t.to_json(), "{}");
        assert!(t.of(SessionKind::Drag).is_none());
        for ms in [2u64, 4, 6] {
            t.record(SessionKind::Drag, Duration::from_millis(ms));
        }
        t.record(SessionKind::PairTune, Duration::from_micros(1500));
        assert_eq!(t.of(SessionKind::Drag).map(|p| p.len()), Some(3));
        assert_eq!(
            t.to_json(),
            "{\"drag\":{\"updates\":3,\"p50_ms\":4.000,\"p95_ms\":6.000,\"max_ms\":6.000},\
             \"pair_tune\":{\"updates\":1,\"p50_ms\":1.500,\"p95_ms\":1.500,\"max_ms\":1.500}}"
        );
    }
}
