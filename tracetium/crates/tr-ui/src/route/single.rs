//! Place › Interactive Routing (single net): the session state and its per-frame step (moved out of `lib.rs`
//! unchanged – Q-042 step 1).
use super::{Frame, Outcome};
use crate::project::LoadedBoard;

/// State of an interactive routing session on a board (router world of the board as it was at the last commit).
pub struct RouteSession {
    pub doc: String,
    pub world: tr_route::world::World,
    /// Start point, copper layer, net of the route in progress.
    pub start: Option<(tr_model::Point, u8, Option<tr_model::NetId>)>,
    /// Preview of the head (tracks: start, end, width, copper layer) and whether it reaches the cursor.
    pub preview: Vec<(tr_model::Point, tr_model::Point, tr_model::Coord, u8)>,
    pub reached: bool,
    /// The last preview was cut short by an obstacle (it may be empty: the start itself touches the obstacle's
    /// clearance) – Stop At First Obstacle says so in the heads-up display.
    pub stopped: bool,
    /// Conflict mode (Shift+R cycles them – [`RouteUiMode::next_enabled`]; Inspector MODE).
    pub mode: RouteUiMode,
    /// Corner style (Shift+Space cycles 45° → 90° → Arc; Inspector CORNERS).
    pub corner: RouteCorner,
    /// Track width typed in the Inspector (None = the width rule's preferred value).
    pub width: Option<tr_model::Coord>,
    /// Via diameter / hole typed in the Inspector (None = the via-style rule's preferred values).
    pub via: (Option<tr_model::Coord>, Option<tr_model::Coord>),
    /// Length of the copper placed by the clicks of the route in progress, after its end of the last one (Inspector
    /// LENGTH = this + the head preview).
    pub routed: tr_model::Coord,
    /// Shoved copper of the preview (new geometry of moved tracks: start, end, width, copper layer).
    pub moved: Vec<(tr_model::Point, tr_model::Point, tr_model::Coord, u8)>,
    /// Editor revision the world was imported at (re-imported after any other edit, undo, redo).
    pub rev: u64,
    /// Wall times of the last preview updates (see [`super::FrameProf`]).
    pub prof: super::FrameProf,
    /// Per segment of `preview`: it lies behind the look-ahead corner – drawn hollow, a click does not place it
    /// (all false while look-ahead is off or the head is one piece).
    pub ahead: Vec<bool>,
    /// Look-ahead mode as of the last frame (key `1`; shown in the heads-up display).
    pub lookahead: bool,
    /// Why the last click placed nothing (heads-up display), until the next click or Esc.
    pub note: Option<&'static str>,
    /// The clicks of the route in progress, newest last (Backspace takes the last one back).
    pub placed: Vec<super::Placed<Start>>,
    /// Where the route in progress began (the first click) – one end of the loop a re-route closes.
    pub origin: Option<Start>,
    /// Copper this route has placed so far: it is the NEW path, never part of the old loop.
    pub own: Vec<tr_model::ObjectId>,
    /// Q-178: stretches of this route that were not placed because old copper of the net already covered them –
    /// (index of the click in `placed`, the old track, the stretch). When a later click's loop removal takes that
    /// old track, the stretch is placed then (the route stays connected).
    pub covered: Vec<(usize, tr_model::ObjectId, tr_route::model::NewCopper)>,
    /// Follow mode (Shift+F, Q-051 spec §4): armed – the next click picks the object –, or running along a contour.
    pub follow: Option<FollowState>,
    /// What key `3` chose last (`None` = nothing yet: the preferred width, or the typed one); the width typed in
    /// the panel (the User step of the cycle).
    pub width_pick: Option<super::RulePick>,
    pub user_width: Option<tr_model::Coord>,
    /// The same for key `4` (via diameter and hole together).
    pub via_pick: Option<super::RulePick>,
    pub user_via: (Option<tr_model::Coord>, Option<tr_model::Coord>),
    /// The rule that keeps the head from the cursor (KB-0306, Q-095), while the head does not reach it.
    pub blocked_by: Option<String>,
    /// Where locked copper stopped a push (lock mark, Q-095).
    pub locked_at: Option<tr_model::Point>,
}

/// The sizes chosen for Interactive Routing on a board: what was typed in the panel and where keys `3` and `4` stand.
/// The board keeps them when the command ends, so the next one starts with them; Use rule values clears them. Min and Max
/// are kept as such: their numbers are those of the net being routed ([`RouteSession::settings`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RouteSizes {
    width: Option<tr_model::Coord>,
    via: (Option<tr_model::Coord>, Option<tr_model::Coord>),
    width_pick: Option<super::RulePick>,
    user_width: Option<tr_model::Coord>,
    via_pick: Option<super::RulePick>,
    user_via: (Option<tr_model::Coord>, Option<tr_model::Coord>),
}

/// Follow mode of a route in progress.
#[derive(Clone, Debug, PartialEq)]
pub enum FollowState {
    /// Shift+F was pressed: the next click picks the object to follow (it places nothing).
    Armed,
    /// The head runs along the picked contour; a click places it.
    On {
        follow: tr_route::follow::Follow,
        /// Signed way along the contour so far (keeps the head on the way round it took first).
        progress: Option<f64>,
        /// The last head was cut short by another object.
        blocked: bool,
    },
}

/// Where a head starts: point, copper layer, net.
pub type Start = (tr_model::Point, u8, Option<tr_model::NetId>);

/// Centre of the pad of net `net` under `raw` on copper `layer` – where a route of that net ends when the cursor is
/// over the pad. `None`: no net, no such pad there, or the pad the route starts from.
pub(crate) fn pad_target(
    board: &tr_model::Board,
    raw: tr_model::Point,
    tol: tr_model::Coord,
    layer: u8,
    net: Option<tr_model::NetId>,
    start: tr_model::Point,
) -> Option<tr_model::Point> {
    net?;
    tr_render::board_pick::pad_at(board, raw, tol, Some(tr_model::Layer::Copper(layer)))
        .filter(|p| p.net == net && p.position != start)
        .map(|p| p.position)
}

/// Heads-up text when a look-ahead click cannot place the copper up to the corner on its own.
pub const CANNOT_PLACE: &str =
    "Cannot place here: the copper up to the corner does not fit on its own";

/// Interactive routing conflict mode (Inspector MODE; Shift+R cycles them in the reference order Ignore → Walkaround
/// → Push → HugNPush → Stop At First Obstacle, skipping the modes switched off in the preferences – Q-051 spec §2).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum RouteUiMode {
    #[default]
    Walkaround,
    Push,
    /// Hug first, push only where walking around cannot reach the cursor.
    HugNPush,
    /// The head ends in front of the first obstacle; nothing is moved or walked around.
    StopAtFirst,
    Ignore,
}

impl RouteUiMode {
    pub const ALL: [RouteUiMode; 5] = [
        RouteUiMode::Walkaround,
        RouteUiMode::Push,
        RouteUiMode::HugNPush,
        RouteUiMode::StopAtFirst,
        RouteUiMode::Ignore,
    ];
    /// Inspector button text.
    pub fn label(self) -> &'static str {
        match self {
            RouteUiMode::Walkaround => "Walkaround",
            RouteUiMode::Push => "Push",
            RouteUiMode::HugNPush => "HugNPush",
            RouteUiMode::StopAtFirst => "Stop",
            RouteUiMode::Ignore => "Ignore",
        }
    }
    /// Messages line text (RefEDA mode names).
    pub fn long_name(self) -> &'static str {
        match self {
            RouteUiMode::Walkaround => "Walkaround",
            RouteUiMode::Push => "Push (shove)",
            RouteUiMode::HugNPush => "HugNPush Obstacles",
            RouteUiMode::StopAtFirst => "Stop At First Obstacle",
            RouteUiMode::Ignore => "Ignore Obstacles",
        }
    }
    /// What the mode does, for hover texts and the preference list.
    pub fn what(self) -> &'static str {
        match self {
            RouteUiMode::Walkaround => "The route goes around copper in the way; nothing is moved.",
            RouteUiMode::Push => "Free tracks and vias in the way are pushed aside.",
            RouteUiMode::HugNPush => {
                "The route hugs copper in the way and pushes it only where going around cannot reach the cursor."
            }
            RouteUiMode::StopAtFirst => {
                "The route ends in front of the first obstacle; nothing is moved and nothing is gone around."
            }
            RouteUiMode::Ignore => "The route goes where the cursor asks; conflicts are only shown.",
        }
    }
    /// The next mode of the Shift+R cycle (every mode enabled).
    pub fn next(self) -> RouteUiMode {
        match self {
            RouteUiMode::Walkaround => RouteUiMode::Push,
            RouteUiMode::Push => RouteUiMode::HugNPush,
            RouteUiMode::HugNPush => RouteUiMode::StopAtFirst,
            RouteUiMode::StopAtFirst => RouteUiMode::Ignore,
            RouteUiMode::Ignore => RouteUiMode::Walkaround,
        }
    }
    /// The next mode of the Shift+R cycle that is not switched off in `prefs` (this mode again when it is the only
    /// one left).
    pub fn next_enabled(self, prefs: &RoutePrefs) -> RouteUiMode {
        let mut m = self.next();
        for _ in 0..Self::ALL.len() {
            if prefs.enabled(m) {
                return m;
            }
            m = m.next();
        }
        self
    }
    pub fn router(self) -> tr_route::router::RouteMode {
        match self {
            RouteUiMode::Walkaround => tr_route::router::RouteMode::Walkaround,
            RouteUiMode::Push => tr_route::router::RouteMode::Shove,
            RouteUiMode::HugNPush => tr_route::router::RouteMode::HugAndPush,
            RouteUiMode::StopAtFirst => tr_route::router::RouteMode::StopAtFirst,
            RouteUiMode::Ignore => tr_route::router::RouteMode::HighlightCollisions,
        }
    }
}

/// Tools › PCB Preferences › Interactive Routing – kept with the placement defaults (`placement.json`). Everything
/// defaults to `false`: every conflict mode is in the Shift+R cycle.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct RoutePrefs {
    /// Conflict modes taken out of the Shift+R cycle (the Inspector buttons still choose any mode).
    pub no_walkaround: bool,
    pub no_push: bool,
    pub no_hug_push: bool,
    pub no_stop: bool,
    pub no_ignore: bool,
    /// Automatic loop removal switched OFF (Shift+D while routing): a re-route leaves the old copper between its
    /// two ends on the board (Q-051 spec §3).
    pub keep_loops: bool,
    /// Loop removal sub-option "Remove Loops With Vias" switched OFF: an old path through a via stays.
    pub loops_keep_vias: bool,
    /// Loop removal sub-option "Remove Net Antennas" switched OFF: dead ends left at the ends of the removed
    /// path stay.
    pub keep_antennas: bool,
    /// Automatically Terminate Routing switched OFF (Q-102, Q-129): by default a click that ends on a pad of the
    /// routed net (not the start pad) finishes the route – the reference's default is on (its differential pair
    /// routing page: "Automatically Terminate Routing (default on)"). Off: routing goes on from the pad.
    pub no_auto_terminate: bool,
}

impl RoutePrefs {
    /// Automatically Terminate Routing is on.
    pub fn auto_terminate(&self) -> bool {
        !self.no_auto_terminate
    }
}

impl RoutePrefs {
    fn slot(&mut self, m: RouteUiMode) -> &mut bool {
        match m {
            RouteUiMode::Walkaround => &mut self.no_walkaround,
            RouteUiMode::Push => &mut self.no_push,
            RouteUiMode::HugNPush => &mut self.no_hug_push,
            RouteUiMode::StopAtFirst => &mut self.no_stop,
            RouteUiMode::Ignore => &mut self.no_ignore,
        }
    }
    /// `m` takes part in the Shift+R cycle.
    pub fn enabled(&self, m: RouteUiMode) -> bool {
        let mut c = *self;
        !*c.slot(m)
    }
    /// Put `m` into / take it out of the cycle; the last enabled mode cannot be taken out (returns `false`).
    pub fn set_enabled(&mut self, m: RouteUiMode, on: bool) -> bool {
        if !on
            && RouteUiMode::ALL
                .iter()
                .filter(|x| self.enabled(**x))
                .count()
                <= 1
            && self.enabled(m)
        {
            return false;
        }
        *self.slot(m) = !on;
        true
    }
}

/// Interactive routing corner style (BRAND.md §6: corners 45° / 90° / Arc).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum RouteCorner {
    #[default]
    C45,
    C90,
    Arc,
}

impl RouteCorner {
    pub const ALL: [RouteCorner; 3] = [RouteCorner::C45, RouteCorner::C90, RouteCorner::Arc];
    pub fn label(self) -> &'static str {
        match self {
            RouteCorner::C45 => "45°",
            RouteCorner::C90 => "90°",
            RouteCorner::Arc => "Arc",
        }
    }
    pub fn next(self) -> RouteCorner {
        match self {
            RouteCorner::C45 => RouteCorner::C90,
            RouteCorner::C90 => RouteCorner::Arc,
            RouteCorner::Arc => RouteCorner::C45,
        }
    }
}

impl RouteSession {
    /// A new session on a board (default mode / corners, rule widths).
    pub fn new(doc: &str, board: &tr_model::Board, rev: u64) -> RouteSession {
        RouteSession {
            doc: doc.to_string(),
            world: tr_route::model::import(board),
            start: None,
            preview: Vec::new(),
            reached: false,
            stopped: false,
            mode: RouteUiMode::default(),
            corner: RouteCorner::default(),
            width: None,
            via: (None, None),
            routed: 0,
            moved: Vec::new(),
            rev,
            prof: super::FrameProf::default(),
            ahead: Vec::new(),
            lookahead: false,
            note: None,
            placed: Vec::new(),
            origin: None,
            own: Vec::new(),
            covered: Vec::new(),
            follow: None,
            width_pick: None,
            user_width: None,
            via_pick: None,
            user_via: (None, None),
            blocked_by: None,
            locked_at: None,
        }
    }

    /// The sizes chosen in this session.
    pub fn sizes(&self) -> RouteSizes {
        RouteSizes {
            width: self.width,
            via: self.via,
            width_pick: self.width_pick,
            user_width: self.user_width,
            via_pick: self.via_pick,
            user_via: self.user_via,
        }
    }

    /// Go on with the sizes of an earlier session.
    pub fn take_sizes(&mut self, s: RouteSizes) {
        (self.width, self.via) = (s.width, s.via);
        (self.width_pick, self.user_width) = (s.width_pick, s.user_width);
        (self.via_pick, self.user_via) = (s.via_pick, s.user_via);
    }

    /// The panel's Width field was typed: the User step of key `3`.
    pub fn type_width(&mut self, v: tr_model::Coord) {
        self.width = Some(v);
        self.user_width = Some(v);
        self.width_pick = Some(super::RulePick::User);
    }

    /// The panel's via diameter / hole fields were typed: the User step of key `4`.
    pub fn type_via(&mut self, diameter: Option<tr_model::Coord>, hole: Option<tr_model::Coord>) {
        if let Some(d) = diameter {
            self.via.0 = Some(d);
            self.user_via.0 = Some(d);
        }
        if let Some(h) = hole {
            self.via.1 = Some(h);
            self.user_via.1 = Some(h);
        }
        self.via_pick = Some(super::RulePick::User);
    }

    /// The pick key `3` stands on now.
    pub fn width_pick_now(&self) -> super::RulePick {
        self.width_pick.unwrap_or(if self.width.is_some() {
            super::RulePick::User
        } else {
            super::RulePick::Preferred
        })
    }

    /// The pick key `4` stands on now.
    pub fn via_pick_now(&self) -> super::RulePick {
        self.via_pick.unwrap_or(if self.via != (None, None) {
            super::RulePick::User
        } else {
            super::RulePick::Preferred
        })
    }

    /// Key `3`: the next width of the Width rule for `net` on copper layer `layer` (Min → Preferred → Max → the
    /// typed width). Preferred follows the rule (no fixed value is kept).
    pub fn next_width(
        &mut self,
        board: &tr_model::Board,
        net: Option<tr_model::NetId>,
        layer: u8,
    ) -> super::RulePick {
        let pick = self.width_pick_now().next(self.user_width.is_some());
        let r = board.width_rule(net, tr_model::Layer::Copper(layer));
        self.width = match pick {
            super::RulePick::Preferred => None,
            p => Some(p.of(r, self.user_width)),
        };
        self.width_pick = Some(pick);
        pick
    }

    /// Key `4`: the next via size of the Routing Via Style rule for `net` (diameter and hole together).
    pub fn next_via(
        &mut self,
        board: &tr_model::Board,
        net: Option<tr_model::NetId>,
    ) -> super::RulePick {
        let has_user = self.user_via != (None, None);
        let pick = self.via_pick_now().next(has_user);
        let (d, h) = board.via_style(net);
        self.via = match pick {
            super::RulePick::Preferred => (None, None),
            p => (
                Some(p.of(d, self.user_via.0)),
                Some(p.of(h, self.user_via.1)),
            ),
        };
        self.via_pick = Some(pick);
        pick
    }

    /// Router settings of this session: the board's rules for the net / layer, then the Inspector choices.
    pub fn settings(
        &self,
        board: &tr_model::Board,
        net: Option<tr_model::NetId>,
        layer: u8,
    ) -> tr_route::router::RouteSettings {
        let mut s =
            tr_route::router::RouteSettings::from_rules(board, net, layer, self.mode.router());
        // Min and Max are the ones of the rule for this net and layer; only a typed size is a fixed number
        use super::RulePick::{Max, Min};
        if let Some(p @ (Min | Max)) = self.width_pick {
            s.width = p.of(board.width_rule(net, tr_model::Layer::Copper(layer)), None);
        } else if let Some(w) = self.width {
            s.width = w;
        }
        if let Some(p @ (Min | Max)) = self.via_pick {
            let (d, h) = board.via_style(net);
            (s.via_diameter, s.via_hole) = (p.of(d, None), p.of(h, None));
        } else {
            // (a typed diameter leaves the hole to the rule, and the other way round)
            let typed = self.via_pick == Some(super::RulePick::User);
            let (d, h) = if typed { self.user_via } else { self.via };
            s.via_diameter = d.unwrap_or(s.via_diameter);
            s.via_hole = h.unwrap_or(s.via_hole);
        }
        match self.corner {
            RouteCorner::C45 => {}
            RouteCorner::C90 => {
                s.corner = tr_route::line::CornerMode::Ortho90 { x_first: true };
            }
            RouteCorner::Arc => {
                // tangent arcs at the 45° corners; radius 2 × track width (design default, UNPROVEN vs RefEDA)
                s.arc_radius = s.width.saturating_mul(2);
            }
        }
        s
    }

    /// Length of the head preview (not yet committed).
    pub fn head_length(&self) -> tr_model::Coord {
        self.preview
            .iter()
            .map(|(a, b, _, _)| {
                let (dx, dy) = ((b.x - a.x) as f64, (b.y - a.y) as f64);
                (dx * dx + dy * dy).sqrt().round() as tr_model::Coord
            })
            .sum()
    }
}

/// One frame of Place › Interactive Routing on board `doc`: Shift+R / Shift+Space cycle mode and corner style, the
/// first click picks the start (a pad centre when one is under the cursor), then the head follows the cursor – a fresh
/// router on the session's world each frame –, a click fixes it (one undo step), `*` / Ctrl+Shift+wheel drops a via and
/// goes on on the next layer, Esc / right-click drops the head, a second Esc leaves the tool.
///
/// Look-ahead mode (`f.lookahead`, key `1`): the last straight piece of the head – with the arc that leads into it –
/// is only shown (`ahead`); a click places the previewed copper up to the corner before it (tr-route `commit_to`,
/// never a new route to that corner) and the head goes on from that corner. A head of one piece is placed whole.
/// Backspace takes the last click of the route back (the editor's undo, when nothing else changed the board since).
pub(crate) fn frame(
    slot: &mut Option<RouteSession>,
    doc: &str,
    lb: &mut LoadedBoard,
    f: &Frame,
) -> Outcome {
    let (click, esc, cursor, layer, tol, layer_wheel) =
        (f.click, f.esc, f.cursor, f.layer, f.tol, f.layer_wheel);
    let mut out = Outcome::default();
    // paused by Tab (Q-010): Properties shows the tool, clicks do nothing
    if slot.as_ref().is_none_or(|r| r.doc != doc) {
        let mut rs = RouteSession::new(doc, lb.board(), lb.ed.revision);
        rs.take_sizes(lb.route_sizes);
        *slot = Some(rs);
    }
    if let Some(rs) = slot.as_mut().filter(|r| r.rev != lb.ed.revision) {
        // another edit, undo or redo: the clicks of this route are no longer the editor's last steps
        rs.world = tr_route::model::import(lb.board());
        rs.rev = lb.ed.revision;
        rs.placed.clear();
        // the route's earlier pieces are ordinary board copper now: a loop is looked for from where the head is
        rs.origin = rs.start;
        rs.own.clear();
        rs.covered.clear();
    }
    let rs = slot.as_mut().expect("session");
    rs.lookahead = f.lookahead;
    // follow mode (Shift+F): arm it on a route in progress, or leave it; Backspace leaves it too (nothing placed)
    let mut back = f.back;
    if f.toggle_follow {
        if rs.follow.take().is_some() {
            out.messages
                .push("Interactive Routing: follow mode left – nothing placed".into());
        } else if rs.start.is_some() {
            rs.follow = Some(FollowState::Armed);
            out.messages.push(
                "Interactive Routing: follow mode – click the object the route shall run along (Backspace: back to normal routing)"
                    .into(),
            );
        } else {
            out.messages
                .push("Interactive Routing: follow mode needs a route in progress – click its start first".into());
        }
    }
    if back && rs.follow.is_some() {
        rs.follow = None;
        back = false;
        rs.preview.clear();
        rs.ahead.clear();
        out.messages
            .push("Interactive Routing: follow mode left – nothing placed".into());
    }
    if back && rs.start.is_some() {
        match super::step_back(&mut rs.placed, lb) {
            Some(p) => {
                rs.start = Some(p.start);
                rs.routed = p.routed;
                let n = rs.placed.len();
                rs.covered.retain(|c| c.0 < n);
                rs.world = tr_route::model::import(lb.board());
                rs.rev = lb.ed.revision;
                rs.preview.clear();
                rs.ahead.clear();
                rs.moved.clear();
                rs.note = None;
                out.messages.push(
                    "Interactive Routing: the last placed piece is back in the preview".into(),
                );
            }
            None => out
                .messages
                .push("Interactive Routing: nothing placed in this route to take back".into()),
        }
    }
    if f.next_mode {
        rs.mode = rs.mode.next_enabled(&f.routing);
        out.messages
            .push(format!("Interactive Routing mode: {}", rs.mode.long_name()));
    }
    // Shift+Space (RefEDA): next corner style 45° → 90° → Arc
    if f.next_corner {
        rs.corner = rs.corner.next();
        out.messages.push(format!(
            "Interactive Routing corners: {}",
            rs.corner.label()
        ));
    }
    let li = match layer {
        tr_model::Layer::Copper(i) => i,
        _ => 0,
    };
    // `3` / `4` (Q-042 spec §2, Q-095): next width / via size of the rules – Min → Preferred → Max → typed
    if f.width_next || f.via_next {
        let (net, l) = match rs.start {
            Some((_, l, n)) => (n, l),
            None => (None, li),
        };
        let board = lb.board();
        if f.width_next {
            let pick = rs.next_width(board, net, l);
            out.messages.push(format!(
                "Interactive Routing: width {:.3} mm ({} of the Width rule)",
                tr_model::units::to_mm(rs.settings(board, net, l).width),
                pick.label()
            ));
        }
        if f.via_next {
            let pick = rs.next_via(board, net);
            let s = rs.settings(board, net, l);
            out.messages.push(format!(
                "Interactive Routing: via {:.3} / {:.3} mm ({} of the Routing Via Style rule)",
                tr_model::units::to_mm(s.via_diameter),
                tr_model::units::to_mm(s.via_hole),
                pick.label()
            ));
        }
    }
    lb.route_sizes = rs.sizes();
    if let (true, Some(start), Some(c)) = (rs.follow.is_some(), rs.start, cursor) {
        follow_frame(rs, lb, f, start, c, &mut out);
    } else if let (Some((s0, sl, sn)), Some(c)) = (rs.start, cursor) {
        // preview (and commit on click): a fresh router on the session's world each frame
        let board = lb.board();
        let rules = tr_route::model::BoardRules::with_overrides(board, &rs.world);
        let settings = rs.settings(board, sn, sl);
        let mut r = tr_route::router::Router::new(&rs.world, &rules, settings.clone());
        let net = tr_route::item::net_of(sn);
        // Q-122: SMD To Corner / SMD Entry stubs out of the start pad and into the pad under the cursor
        let mut stubs = super::smdstub::plan(
            board,
            &rs.world,
            &rules,
            (s0, sl, sn),
            c,
            f.raw.unwrap_or(c),
            tol,
            settings.width,
        );
        let mut started = r.start(stubs.exit.map_or(s0, |s| s.end), sl, net).is_ok();
        if !started && stubs.exit.is_some() {
            // the stub's end is blocked for the router itself: no stub (the rules are ignored there)
            stubs.exit = None;
            started = r.start(s0, sl, net).is_ok();
        }
        // the head ends at the centre of a pad of its net under the cursor (the pad's hot spot – where the start
        // click snaps too), not at the grid point beside it; an entry stub comes first
        let target = stubs.entry.map_or_else(
            || pad_target(board, f.raw.unwrap_or(c), tol, sl, sn, s0).unwrap_or(c),
            |s| s.end,
        );
        if started {
            // look-ahead: the corner a click cuts at, and that corner on the board
            let mut cut: Option<(usize, tr_model::Point)> = None;
            if let Ok(pv) = r.update(target) {
                cut = super::look_cut(f.lookahead, pv.corners.len()).map(|k| (k, pv.corners[k]));
                rs.reached = pv.reached;
                rs.stopped = !pv.reached;
                rs.moved = pv
                    .changed
                    .iter()
                    .filter_map(|it| match it.shape {
                        tr_route::item::Shape::Track { a, b, width, layer } => {
                            Some((a, b, width, layer))
                        }
                        _ => None,
                    })
                    .collect();
                rs.preview = pv
                    .items
                    .iter()
                    .filter_map(|it| match it.shape {
                        tr_route::item::Shape::Track { a, b, width, layer } => {
                            Some((a, b, width, layer))
                        }
                        _ => None,
                    })
                    .collect();
                rs.ahead = super::ahead_flags(&rs.preview, &pv.corners, cut.map(|c| c.0));
                if let Some(s) = stubs.exit {
                    rs.preview.insert(0, (s.centre, s.end, settings.width, sl));
                    rs.ahead.insert(0, false);
                }
                if let (Some(s), true) = (stubs.entry, pv.reached) {
                    let last = rs.ahead.last().copied().unwrap_or(false);
                    rs.preview.push((s.end, s.centre, settings.width, sl));
                    rs.ahead.push(last);
                }
                // KB-0306 (Q-095): the head stops short – name the rule that keeps it away; a push that hit
                // locked copper gets the lock mark there
                rs.locked_at = pv
                    .shove_fallback
                    .as_ref()
                    .and_then(|e| super::drag::locked_point(&rs.world, lb, e, c));
                rs.blocked_by = if pv.reached || rs.mode == RouteUiMode::Ignore {
                    None
                } else {
                    let end = pv
                        .items
                        .iter()
                        .rev()
                        .find_map(|it| match it.shape {
                            tr_route::item::Shape::Track { b, layer, .. } if layer == sl => Some(b),
                            _ => None,
                        })
                        .unwrap_or(s0);
                    super::blocking::blocking_rule(
                        board,
                        &rs.world,
                        &rules,
                        sn,
                        sl,
                        settings.width,
                        end,
                        c,
                    )
                };
            }
            // '*' (RefEDA: next signal layer): a via at the head's end, routing goes on
            // on the next copper layer (fixed like a click)
            let star = f.star;
            let ncu = board.copper_count().max(1);
            let step = if star { 1 } else { layer_wheel.signum() };
            let next_layer = ((sl as i64 + step).rem_euclid(ncu as i64)) as _;
            let star = star || layer_wheel != 0;
            let switched = star && ncu > 1 && rs.reached && r.switch_layer(next_layer).is_ok();
            if click || switched {
                // a layer change fixes the whole head (the via sits at its end); a look-ahead click the
                // previewed copper up to the corner before the last piece
                let cut = cut.filter(|_| !switched);
                let res = match cut {
                    Some((k, _)) => r.commit_to(k),
                    None => r.commit(),
                };
                rs.note = match res {
                    Err(tr_route::router::RouteError::PrefixBlocked) => Some(CANNOT_PLACE),
                    _ => None,
                };
                if let Ok(tx) = res {
                    let mut edit =
                        tr_route::model::to_model_edit(&tx, &rs.world, settings.via_hole);
                    // Q-122: the stubs are copper of this click (the entry stub only when the head reached the
                    // pad and the whole head is placed)
                    let entry = stubs
                        .entry
                        .filter(|_| rs.reached && cut.is_none() && !switched);
                    if !edit.added.is_empty() || entry.is_some() {
                        let track = |a, b| tr_route::model::NewCopper::Track {
                            layer: sl,
                            start: a,
                            end: b,
                            width: settings.width,
                            net: sn,
                        };
                        if let Some(s) = stubs.exit {
                            edit.added.insert(0, track(s.centre, s.end));
                        }
                        if let Some(s) = entry {
                            edit.added.push(track(s.end, s.centre));
                        }
                        let placed = super::smdstub::Stubs {
                            entry,
                            ..stubs.clone()
                        };
                        out.messages.extend(placed.message());
                    }
                    super::snap_route_edit(&mut edit);
                    // R-Q-129: the end of the routed head itself (the router's), not the last track of the edit –
                    // that may be copper of another net the click shoved, and a head whose last corner is an arc up
                    // to the pad has no track there; with an SMD entry stub the stub's pad end
                    let end = match cut {
                        Some((_, corner)) => Some(super::snap_point(corner)),
                        None => entry
                            .map(|s| super::snap_point(s.centre))
                            .or_else(|| r.committed_end().map(super::snap_point)),
                    };
                    let blocked: Vec<_> = edit
                        .removed
                        .iter()
                        .copied()
                        .filter(|id| lb.ed.deletable(&[*id]).is_empty())
                        .collect();
                    if !blocked.is_empty() {
                        out.messages.push(format!(
                                                "Interactive Routing: the shove would move {} object(s) the board editor cannot replace yet (part of a component / pour) – not applied",
                                                blocked.len()
                                            ));
                        edit.added.clear();
                        edit.removed.clear();
                    }
                    let applied = !edit.added.is_empty();
                    let routed_before = rs.routed;
                    if applied {
                        // R-Q-129: only this net's copper is routed length (not the shoved copper of other nets)
                        let own_net = |a: &tr_route::model::NewCopper| match a {
                            tr_route::model::NewCopper::Track { net, .. }
                            | tr_route::model::NewCopper::Via { net, .. }
                            | tr_route::model::NewCopper::Arc { net, .. } => *net == sn,
                        };
                        rs.routed += edit
                            .added
                            .iter()
                            .filter(|a| own_net(a))
                            .map(|a| match a {
                                tr_route::model::NewCopper::Track { start, end, .. } => {
                                    let (dx, dy) =
                                        ((end.x - start.x) as f64, (end.y - start.y) as f64);
                                    (dx * dx + dy * dy).sqrt().round() as tr_model::Coord
                                }
                                tr_route::model::NewCopper::Arc {
                                    radius,
                                    start_angle,
                                    end_angle,
                                    ..
                                } => ((end_angle - start_angle).rem_euclid(360.0).to_radians()
                                    * *radius as f64)
                                    .round()
                                    as tr_model::Coord,
                                _ => 0,
                            })
                            .sum::<tr_model::Coord>();
                        // automatic loop removal (Q-051 spec §3): when this click joins copper of the net that
                        // was connected to where the route began, the old copper between goes – same undo step
                        let mut n_route = edit.added.len();
                        let mut own_mask: Vec<bool> = edit.added.iter().map(own_net).collect();
                        // Q-102: Edit Net › Remove Loops off keeps this net's loops (the board-wide switch stays on)
                        let net_off = sn
                            .and_then(|n| lb.board().net(n))
                            .filter(|n| n.keep_loops)
                            .map(|n| n.name.clone());
                        if !f.routing.keep_loops {
                            if let (Some((o0, ol, _)), Some(e)) = (rs.origin, end) {
                                let mut probe = edit.clone();
                                let note = remove_loop(
                                    rs,
                                    lb,
                                    if net_off.is_some() {
                                        &mut probe
                                    } else {
                                        &mut edit
                                    },
                                    net,
                                    ((o0, ol), (e, sl)),
                                    settings.width,
                                    &f.routing,
                                );
                                match (&net_off, note) {
                                    (Some(name), Some(n)) if n.contains("loop removed") => {
                                        out.messages.push(format!(
                                            "Interactive Routing: the old route stays beside the new one (a loop) – loop removal is off for net {name} (Edit Net › Remove Loops)"
                                        ));
                                    }
                                    (Some(_), _) => {}
                                    (None, n) => out.messages.extend(n),
                                }
                            }
                        }
                        // Q-178: a stretch an earlier click left out (old copper covered it) is placed now when this
                        // click's loop removal takes that old copper – joined to the route's own track it continues
                        bring_back_covered(rs, lb, &mut edit, &mut n_route, &mut own_mask);
                        // Q-178: the new copper never lies on top of a track of its net that is already there – the
                        // stretch an old track covers is not placed again (a wider new track cuts the old one instead)
                        let trimmed =
                            tr_route::model::trim_stacked(&mut edit, lb.board(), n_route, &|id| {
                                !lb.ed.deletable(&[id]).is_empty()
                            });
                        let own_mask: Vec<bool> =
                            trimmed.from.iter().map(|&i| own_mask[i]).collect();
                        let n_route = trimmed.from.len();
                        let click = rs.placed.len();
                        rs.covered
                            .extend(trimmed.covered.into_iter().map(|(id, c)| (click, id, c)));
                        if edit.added.is_empty() && edit.removed.is_empty() {
                            out.messages.push(
                                "Interactive Routing: the route runs on copper of its net that is already there – nothing new placed"
                                    .into(),
                            );
                        } else {
                            let ids = lb.ed.edit_with("Interactive Routing", |b| {
                                tr_route::model::apply(&edit, b)
                            });
                            rs.own.extend(
                                ids.into_iter()
                                    .take(n_route)
                                    .zip(own_mask)
                                    .filter(|(_, own)| *own)
                                    .map(|(id, _)| id),
                            );
                            rs.world = tr_route::model::import(lb.board());
                            rs.rev = lb.ed.revision;
                            rs.placed.push(super::Placed {
                                start: (s0, sl, sn),
                                rev: lb.ed.revision,
                                routed: routed_before,
                            });
                        }
                    }
                    let nl = if switched { next_layer } else { sl };
                    if switched {
                        out.layer = Some(next_layer);
                    }
                    let via_at = edit.added.iter().rev().find_map(|a| match a {
                        tr_route::model::NewCopper::Via { position, .. } => Some(*position),
                        _ => None,
                    });
                    let end = if switched { via_at.or(end) } else { end };
                    // a look-ahead click whose copper was not applied leaves the head where it was
                    if applied || cut.is_none() {
                        rs.start = end.map(|e| (e, nl, sn)).or(rs.start);
                    }
                    // Q-102 Automatically Terminate Routing: the route reached a pad of its net – it is finished
                    let target =
                        (f.routing.auto_terminate() && applied && !switched && cut.is_none())
                            .then_some(end)
                            .flatten()
                            .and_then(|e| {
                                let board = lb.board();
                                let pad = tr_render::board_pick::pad_at(
                                    board,
                                    e,
                                    tr_model::units::UNITS_PER_NM * 1000,
                                    Some(tr_model::Layer::Copper(sl)),
                                )?;
                                (pad.net.is_some()
                                    && pad.net == sn
                                    && rs.origin.is_none_or(|o| o.0 != pad.position))
                                .then(|| pad.name.clone())
                            });
                    if let Some(pad) = target {
                        rs.start = None;
                        rs.origin = None;
                        rs.own.clear();
                        rs.covered.clear();
                        rs.placed.clear();
                        rs.follow = None;
                        out.messages.push(format!(
                            "Interactive Routing: the route reached pad {pad} of its net – finished (Automatically Terminate Routing); click to start the next route"
                        ));
                    }

                    rs.preview.clear();
                    rs.ahead.clear();
                }
            }
        } else if click {
            out.messages
                .push("Interactive Routing: the start point is blocked by other copper".into());
            rs.start = None;
        }
    } else if click {
        if let Some(c) = cursor {
            let raw = f.raw.unwrap_or(c);
            let at = tr_render::board_pick::pad_at(lb.board(), raw, tol, Some(layer))
                .map(|p| p.position)
                .unwrap_or(c);
            let n = tr_render::board_pick::net_at(lb.board(), at, tol, Some(layer));
            rs.start = Some((at, li, n));
            rs.origin = rs.start;
            rs.routed = 0;
            rs.own.clear();
            rs.covered.clear();
            rs.follow = None;
            rs.preview.clear();
            rs.ahead.clear();
            rs.placed.clear();
            rs.note = None;
        }
    }
    if esc {
        if rs.start.is_some() {
            rs.start = None;
            rs.origin = None;
            rs.own.clear();
            rs.covered.clear();
            rs.follow = None;
            rs.preview.clear();
            rs.ahead.clear();
            rs.placed.clear();
            rs.note = None;
        } else {
            *slot = None;
            out.leave = true;
        }
    }
    out
}

/// Q-178: the stretches of this route that earlier clicks left out because old copper of the net covered them come
/// back into `edit` (as the route's own copper, inside the lead `n_route` / `own_mask`) when `edit` removes that old
/// copper. A stretch that continues a straight own track of the same width (collinear, sharing an end) is joined to
/// it: that track is replaced by one track over both, so the route keeps the pieces it had.
fn bring_back_covered(
    rs: &mut RouteSession,
    lb: &LoadedBoard,
    edit: &mut tr_route::model::ModelEdit,
    n_route: &mut usize,
    own_mask: &mut Vec<bool>,
) {
    use tr_route::model::NewCopper;
    type Seg = (tr_model::Point, tr_model::Point);
    let (back, keep): (Vec<_>, Vec<_>) = std::mem::take(&mut rs.covered)
        .into_iter()
        .partition(|c| edit.removed.contains(&c.1));
    rs.covered = keep;
    // collinear and sharing an end: the track over both, else None
    let join = |a: Seg, b: Seg| -> Option<Seg> {
        let (dx, dy) = ((a.1.x - a.0.x) as f64, (a.1.y - a.0.y) as f64);
        let l = (dx * dx + dy * dy).sqrt();
        let line = |p: tr_model::Point| {
            l > 0.0
                && (((p.x - a.0.x) as f64) * dy - ((p.y - a.0.y) as f64) * dx).abs() / l
                    <= tr_model::units::UNITS_PER_UM as f64
        };
        if !(line(b.0) && line(b.1)) {
            return None;
        }
        if a.1 == b.0 {
            Some((a.0, b.1))
        } else if a.1 == b.1 {
            Some((a.0, b.0))
        } else if a.0 == b.1 {
            Some((b.0, a.1))
        } else if a.0 == b.0 {
            Some((b.1, a.1))
        } else {
            None
        }
    };
    for (_, _, c) in back {
        let NewCopper::Track {
            layer,
            start,
            end,
            width,
            net,
        } = c
        else {
            continue;
        };
        let same = |l: u8, w: tr_model::Coord, n: Option<tr_model::NetId>| {
            l == layer && w == width && n == net
        };
        // a track of this edit's own lead first, then a track this route placed earlier
        let in_lead = (0..*n_route).find_map(|i| match edit.added[i] {
            NewCopper::Track {
                layer: l,
                start: s,
                end: e,
                width: w,
                net: n,
            } if same(l, w, n) => join((s, e), (start, end)).map(|j| (i, j)),
            _ => None,
        });
        if let Some((i, (s, e))) = in_lead {
            edit.added[i] = NewCopper::Track {
                layer,
                start: s,
                end: e,
                width,
                net,
            };
            continue;
        }
        let board = lb.board();
        let placed = rs.own.iter().find_map(|id| {
            if board.kind_of(*id) != Some(tr_model::ObjKind::Track) || edit.removed.contains(id) {
                return None;
            }
            let t = board.track(tr_model::TrackId(id.0))?;
            let tr_model::Layer::Copper(l) = t.layer else {
                return None;
            };
            if !same(l, t.width, t.net) || lb.ed.deletable(&[*id]).is_empty() {
                return None;
            }
            join((t.start, t.end), (start, end)).map(|j| (*id, j))
        });
        let (s, e) = match placed {
            Some((id, j)) => {
                edit.removed.push(id);
                j
            }
            None => (start, end),
        };
        edit.added.insert(
            *n_route,
            NewCopper::Track {
                layer,
                start: s,
                end: e,
                width,
                net,
            },
        );
        own_mask.insert(*n_route, true);
        *n_route += 1;
    }
}

/// Loop removal for one click of Interactive Routing: the old copper of the net between where the route began and
/// where this click ends is added to `edit` as removals (cut tracks come back shorter). Returns the Messages line –
/// what was removed, or why a loop was left on the board; nothing when the click closes no loop.
fn remove_loop(
    rs: &RouteSession,
    lb: &LoadedBoard,
    edit: &mut tr_route::model::ModelEdit,
    net: tr_route::item::NetId,
    ends: ((tr_model::Point, u8), (tr_model::Point, u8)),
    width: tr_model::Coord,
    prefs: &RoutePrefs,
) -> Option<String> {
    use tr_route::loops::{Anchor, Kept, LoopSettings};
    // the board before this click, without the copper this route has placed itself
    let mut old = rs.world.clone();
    old.remove_imported(&rs.own.iter().copied().collect());
    let ((a, la), (b, lb_)) = ends;
    let le = tr_route::loops::remove_loop(
        &old,
        net,
        Anchor { at: a, layer: la },
        Anchor { at: b, layer: lb_ },
        width,
        &LoopSettings {
            with_vias: !prefs.loops_keep_vias,
            antennas: !prefs.keep_antennas,
        },
    );
    let at = |p: tr_model::Point| {
        let p = crate::board_origin::shown(lb.board(), p);
        format!(
            "({:.3}, {:.3}) mm",
            tr_model::units::to_mm(p.x),
            tr_model::units::to_mm(p.y)
        )
    };
    if let Some(k) = le.kept {
        let why = match k {
            Kept::Branch(p) => format!("other copper of the net branches off at {}", at(p)),
            Kept::Fixed(p) => format!("it passes a pad or locked copper at {}", at(p)),
            Kept::Wider(p) => format!("it is wider than the new route at {}", at(p)),
            Kept::Via(p) => format!("it passes a via that stays at {}", at(p)),
            Kept::Arc(p) => format!("it holds only a part of an arc at {}", at(p)),
        };
        return Some(format!(
            "Interactive Routing: the old route stays beside the new one (a loop) – {why}"
        ));
    }
    if le.is_empty() {
        return None;
    }
    let removed: Vec<tr_model::ObjectId> = le
        .removed
        .iter()
        .filter_map(|id| rs.world.origin(*id))
        .collect();
    if removed
        .iter()
        .any(|id| lb.ed.deletable(&[*id]).is_empty() || edit.removed.contains(id))
    {
        return Some(
            "Interactive Routing: the old route stays beside the new one (a loop) – part of it cannot be removed by the board editor"
                .into(),
        );
    }
    let board = lb.board();
    let (mut tracks, mut vias) = (0, 0);
    for id in &removed {
        if board.via(tr_model::ViaId(id.0)).is_some() {
            vias += 1;
        } else {
            tracks += 1;
        }
    }
    edit.removed.extend(removed);
    edit.removed.sort_unstable();
    edit.removed.dedup();
    for it in &le.added {
        if let tr_route::item::Shape::Track { a, b, width, layer } = it.shape {
            let (start, end) = (super::snap_point(a), super::snap_point(b));
            if start != end {
                edit.added.push(tr_route::model::NewCopper::Track {
                    layer,
                    start,
                    end,
                    width,
                    net: tr_route::item::model_net(it.net),
                });
            }
        }
    }
    let mut text = format!(
        "Interactive Routing: loop removed – {:.3} mm of the old route ({tracks} track(s)",
        tr_model::units::to_mm(le.length.round() as tr_model::Coord)
    );
    if vias > 0 {
        text.push_str(&format!(", {vias} via(s)"));
    }
    if le.dead_ends > 0 {
        text.push_str(&format!(", {} dead end(s)", le.dead_ends));
    }
    text.push_str("; Shift+D: keep loops)");
    Some(text)
}

/// The item under `p` on copper layer `layer` that follow mode can run along: the nearest one within `tol` of its
/// copper, not copper of the routed net.
fn follow_target(
    world: &tr_route::world::World,
    p: tr_model::Point,
    layer: u8,
    tol: i64,
    net: tr_route::item::NetId,
) -> Option<tr_route::item::ItemId> {
    let bb = tr_route::geom::BBox::of_points(p, p).inflate(tol.max(1));
    world
        .query_bbox(&bb)
        .into_iter()
        .filter_map(|id| world.get(id))
        .filter(|it| it.on_layer(layer) && !it.ignores_tracks())
        .filter(|it| it.net != net || net == tr_route::item::NO_NET)
        .map(|it| (it.core_dist_point(p) - it.half_width() as f64, it.id))
        .filter(|(d, _)| *d <= tol as f64)
        .min_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)))
        .map(|(_, id)| id)
}

/// One frame of follow mode (Q-051 spec §4). Armed: a click picks the object under the pointer – nothing is
/// placed. On: the head runs from the route's head along the picked contour to the point beside the cursor (cut
/// at the first other object); a click places it as one undo step, follow mode ends and routing goes on from the
/// end.
fn follow_frame(
    rs: &mut RouteSession,
    lb: &mut LoadedBoard,
    f: &Frame,
    start: Start,
    c: tr_model::Point,
    out: &mut Outcome,
) {
    let (s0, sl, sn) = start;
    let net = tr_route::item::net_of(sn);
    let settings = rs.settings(lb.board(), sn, sl);
    let style = tr_route::walkaround::TrackStyle {
        width: settings.width,
        layer: sl,
        net,
    };
    rs.moved.clear();
    match rs.follow.take() {
        None => {}
        Some(FollowState::Armed) => {
            rs.preview.clear();
            rs.ahead.clear();
            rs.follow = Some(FollowState::Armed);
            if f.click {
                let rules = tr_route::model::BoardRules::with_overrides(lb.board(), &rs.world);
                let picked = follow_target(&rs.world, f.raw.unwrap_or(c), sl, f.tol, net)
                    .and_then(|id| tr_route::follow::pick(&rs.world, &rules, &style, id, s0));
                match picked {
                    Some(follow) => {
                        out.messages.push(
                            "Interactive Routing: following the picked contour – a click places the copper, Backspace leaves follow mode"
                                .into(),
                        );
                        rs.follow = Some(FollowState::On {
                            follow,
                            progress: None,
                            blocked: false,
                        });
                    }
                    None => out.messages.push(
                        "Interactive Routing: nothing to follow here – click a track, pad or via of another net, or the board edge"
                            .into(),
                    ),
                }
            }
        }
        Some(FollowState::On {
            follow, progress, ..
        }) => {
            let h = {
                let rules = tr_route::model::BoardRules::with_overrides(lb.board(), &rs.world);
                tr_route::follow::head(
                    &rs.world,
                    &rules,
                    &style,
                    settings.corner,
                    s0,
                    &follow,
                    c,
                    progress,
                )
            };
            rs.preview = h
                .path
                .windows(2)
                .map(|w| (w[0], w[1], settings.width, sl))
                .collect();
            rs.ahead = vec![false; rs.preview.len()];
            rs.reached = h.reached;
            rs.stopped = !h.reached;
            if !(f.click && h.path.len() >= 2) {
                rs.follow = Some(FollowState::On {
                    follow,
                    progress: h.progress,
                    blocked: !h.reached,
                });
                return;
            }
            // place the followed head: one undo step, routing goes on from its end
            let tx = tr_route::router::Transaction {
                added: h
                    .path
                    .windows(2)
                    .map(|w| style.segment(w[0], w[1]))
                    .collect(),
                removed: Vec::new(),
                modified: Vec::new(),
                arcs: Vec::new(),
            };
            let mut edit = tr_route::model::to_model_edit(&tx, &rs.world, settings.via_hole);
            super::snap_route_edit(&mut edit);
            let (mut end, mut len) = (None, 0);
            for a in &edit.added {
                if let tr_route::model::NewCopper::Track { start, end: e, .. } = a {
                    let (dx, dy) = ((e.x - start.x) as f64, (e.y - start.y) as f64);
                    len += (dx * dx + dy * dy).sqrt().round() as tr_model::Coord;
                    end = Some(*e);
                }
            }
            let Some(end) = end else {
                return;
            };
            let routed_before = rs.routed;
            rs.routed += len;
            let ids = lb
                .ed
                .edit_with("Interactive Routing", |b| tr_route::model::apply(&edit, b));
            rs.own.extend(ids);
            rs.world = tr_route::model::import(lb.board());
            rs.rev = lb.ed.revision;
            rs.placed.push(super::Placed {
                start,
                rev: lb.ed.revision,
                routed: routed_before,
            });
            rs.start = Some((end, sl, sn));
            rs.preview.clear();
            rs.ahead.clear();
            out.messages.push(format!(
                "Interactive Routing: {:.3} mm placed along the contour – normal routing goes on",
                tr_model::units::to_mm(len)
            ));
        }
    }
}
