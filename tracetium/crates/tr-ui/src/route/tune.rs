//! The three length-tuning commands of the Tools menu (Q-042 spec §6), one session type:
//! Interactive Length Tuning (one net – meanders on the clicked track's chain), Interactive Differential Pair Length
//! Tuning (both members meander together, the gap is kept) and Interactive Pair Skew Tuning (meanders on the shorter
//! member only, until the members differ by no more than the tolerance).
//!
//! Flow of all three: click a routed track → sweep the cursor along it → the pattern grows between the grab point and
//! the cursor → a click places it (ONE undo step) and the tool stays; Esc / right-click drops the pick, a second Esc
//! leaves. The pattern ([`TunePrefs`]: accordion / trombone, amplitude, space, miter, arcs) and the target
//! ([`TargetMode`]: typed, from a net, from the rules) are kept with the placement defaults.
use super::{Frame, Outcome};
use crate::project::LoadedBoard;
use tr_route::diffpair::PairTune;
use tr_route::tune::{MeanderSettings, MeanderStyle, TuneStatus};

/// Which of the three commands a session runs.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TuneKind {
    /// Interactive Length Tuning: one net.
    #[default]
    Net,
    /// Interactive Differential Pair Length Tuning: both members together.
    Pair,
    /// Interactive Pair Skew Tuning: the shorter member only.
    Skew,
}

impl TuneKind {
    /// The command's name (menus, Messages, heads-up display, undo step).
    pub fn name(self) -> &'static str {
        match self {
            TuneKind::Net => "Interactive Length Tuning",
            TuneKind::Pair => "Interactive Differential Pair Length Tuning",
            TuneKind::Skew => "Interactive Pair Skew Tuning",
        }
    }
}

/// Shape of the tuning pattern.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum TunePattern {
    /// Bumps to both sides of the track, one after the other.
    #[default]
    Accordion,
    /// Long folds to one side.
    Trombone,
}

impl TunePattern {
    pub const ALL: [TunePattern; 2] = [TunePattern::Accordion, TunePattern::Trombone];
    pub fn label(self) -> &'static str {
        match self {
            TunePattern::Accordion => "Accordion",
            TunePattern::Trombone => "Trombone",
        }
    }
    fn router(self) -> MeanderStyle {
        match self {
            TunePattern::Accordion => MeanderStyle::Accordion,
            TunePattern::Trombone => MeanderStyle::Trombone,
        }
    }
}

/// Where the target length comes from.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum TargetMode {
    /// The typed value.
    #[default]
    Manual,
    /// The routed length of a net the user clicks.
    FromNet,
    /// The tightest window of the Length and Matched Lengths rules that apply to the net.
    FromRules,
}

impl TargetMode {
    pub const ALL: [TargetMode; 3] = [
        TargetMode::Manual,
        TargetMode::FromNet,
        TargetMode::FromRules,
    ];
    pub fn label(self) -> &'static str {
        match self {
            TargetMode::Manual => "Manual",
            TargetMode::FromNet => "From Net",
            TargetMode::FromRules => "From Rules",
        }
    }
}

/// Pattern and target of the tuning commands – kept with the placement defaults (`placement.json`). Every field maps
/// onto a setting the engine uses; nothing here is decoration.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct TunePrefs {
    pub pattern: TunePattern,
    /// Corners of the bumps: 45° miters (off) or arcs (on). A pair takes one round pattern for both members.
    pub arcs: bool,
    /// Largest bump height; `None` = four times the space (skew tuning: one and a half).
    pub max_amplitude: Option<tr_model::Coord>,
    /// Centre distance of neighbouring pattern legs; `None` (and never less than) width + clearance.
    pub space: Option<tr_model::Coord>,
    /// Miter (or arc radius) of the bump corners in percent of the space, 0 … 50.
    pub miter_pct: u8,
    pub target: TargetMode,
    /// Stop at the target (one net). Off: the pattern fills the way from the pick to the cursor and the length may go
    /// past the target.
    pub clip: bool,
    /// The last manual targets used, newest first (at most five), in mm.
    pub recent_mm: Vec<f64>,
    /// Skew tuning stops when the members differ by no more than this.
    pub skew_tolerance: tr_model::Coord,
    /// Shift+G: the length gauge line in the heads-up display.
    pub gauge: bool,
}

impl Default for TunePrefs {
    fn default() -> Self {
        TunePrefs {
            pattern: TunePattern::default(),
            arcs: false,
            max_amplitude: None,
            space: None,
            miter_pct: 33,
            target: TargetMode::default(),
            clip: true,
            recent_mm: Vec::new(),
            skew_tolerance: tr_model::units::mm(0.025),
            gauge: true,
        }
    }
}

impl TunePrefs {
    /// Largest miter the form and the keys accept, in percent of the space.
    pub const MAX_MITER: u8 = 50;

    /// The engine settings of a pattern: `base` = the engine's own defaults for the track / pair (they carry the
    /// smallest legal space), changed by what the user chose.
    pub fn settings(&self, base: MeanderSettings, kind: TuneKind) -> MeanderSettings {
        let mut ms = base;
        ms.style = self.pattern.router();
        ms.spacing = self.space.unwrap_or(base.spacing).max(base.spacing);
        // skew bumps are small (the engine's own skew tuner: half to one and a half spaces); length patterns
        // one to four spaces
        let (min, max) = if kind == TuneKind::Skew {
            (ms.spacing / 2, 3 * ms.spacing / 2)
        } else {
            (ms.spacing, 4 * ms.spacing)
        };
        ms.min_amplitude = min;
        ms.max_amplitude = self.max_amplitude.unwrap_or(max).max(min);
        ms.chamfer = ms.spacing * tr_model::Coord::from(self.miter_pct.min(Self::MAX_MITER)) / 100;
        ms.arcs = self.arcs;
        ms
    }

    /// A manual target was used: newest first, no value twice, five at most.
    pub fn remember(&mut self, mm: f64) {
        self.recent_mm.retain(|v| (*v - mm).abs() > 1e-9);
        self.recent_mm.insert(0, mm);
        self.recent_mm.truncate(5);
    }
}

/// The window the rules allow for a net's (or a pair's) length.
#[derive(Clone, Debug, PartialEq)]
pub struct RuleTarget {
    /// Lowest allowed length.
    pub lo: f64,
    /// Highest allowed length (`f64::INFINITY` when only a minimum is known).
    pub hi: f64,
    /// The rules the window comes from, in words.
    pub what: String,
}

impl RuleTarget {
    /// The length the tuner aims at: the middle of the window (the minimum when there is no maximum).
    pub fn aim(&self) -> f64 {
        if self.hi.is_finite() {
            (self.lo + self.hi) / 2.0
        } else {
            self.lo
        }
    }
}

fn mm3(v: f64) -> String {
    format!("{:.3} mm", tr_model::units::to_mm(v.round() as i64))
}

/// Target "From Rules" (spec §6): the tightest combination of the rules that apply to `nets` (one net, or both
/// members of a pair) – a Length rule gives [min, max]; a Matched Lengths rule gives [longest − tolerance, longest],
/// longest = the longest routed net of the rule's group; together: highest minimum to lowest maximum. `Err` = the
/// sentence for the user (no rule the model can read, or rules that contradict) – never an invented target.
pub fn target_from_rules(
    board: &tr_model::Board,
    nets: &[tr_model::NetId],
) -> Result<RuleTarget, String> {
    let (mut lo, mut hi) = (0.0f64, f64::INFINITY);
    let mut parts: Vec<String> = Vec::new();
    for &net in nets {
        if let Some((min, max)) = board.length_rule(net) {
            lo = lo.max(min as f64);
            let text = if max > min {
                hi = hi.min(max as f64);
                format!("Length {} … {}", mm3(min as f64), mm3(max as f64))
            } else {
                format!("Length at least {}", mm3(min as f64))
            };
            if !parts.contains(&text) {
                parts.push(text);
            }
        }
        if let Some(g) = tr_route::model::matched_group(board, net) {
            let longest = g
                .nets
                .iter()
                .map(|n| tr_route::model::signal_length(board, *n))
                .fold(0.0f64, f64::max);
            lo = lo.max(longest - g.tolerance as f64);
            hi = hi.min(longest);
            let text = format!(
                "Matched Lengths {} (longest {}, tolerance {})",
                g.rule,
                mm3(longest),
                mm3(g.tolerance as f64)
            );
            if !parts.contains(&text) {
                parts.push(text);
            }
        }
    }
    let names = || {
        nets.iter()
            .map(|n| board.net_name(Some(*n)).unwrap_or("No Net"))
            .collect::<Vec<_>>()
            .join(" / ")
    };
    if parts.is_empty() {
        return Err(format!(
            "this board has no readable length rules for {}",
            names()
        ));
    }
    if lo > hi {
        return Err(format!(
            "the length rules of {} contradict each other ({})",
            names(),
            parts.join("; ")
        ));
    }
    Ok(RuleTarget {
        lo,
        hi,
        what: parts.join("; "),
    })
}

/// The lengths of the last preview, for the heads-up display (board units).
#[derive(Clone, Debug, PartialEq)]
pub struct TuneNumbers {
    /// Length before tuning: the net's routed length; a pair: the mean of its members; skew: the shorter member.
    pub now: f64,
    /// The same with the previewed pattern.
    pub tuned: f64,
    /// What the tuner aims at.
    pub target: f64,
    /// The tuner stops within this distance of the target.
    pub tolerance: f64,
    /// Target "From Rules": the allowed window.
    pub window: Option<(f64, f64)>,
    /// Pair and skew tuning: the members (positive, negative) with the previewed pattern.
    pub members: Option<(f64, f64)>,
    /// The part of `now` the vias add (Q-095: signal length = tracks + arcs + vias; a pair: the mean of its
    /// members).
    pub vias: f64,
}

/// State of a tuning command on one board.
pub struct TuneState {
    pub doc: String,
    pub world: tr_route::world::World,
    /// The command this session runs.
    pub kind: TuneKind,
    /// Picked chain: router item id of the track that is tuned, grab point, copper layer.
    pub start: Option<(u64, tr_model::Point, u8)>,
    /// Manual target in mm: the net's routed length after tuning (a pair: the mean of its members). Proposed at the
    /// pick (the Length rule's maximum when the net has one, else the length now + 2 mm, rounded up) until the user
    /// types or chooses one.
    pub target_mm: f64,
    /// The user typed or chose the manual target – a pick no longer proposes one.
    pub manual_set: bool,
    /// Target "From Net": the net whose routed length is the target (the first click picks it).
    pub from_net: Option<tr_model::NetId>,
    /// Preview of the tuned copper (start, end, width, copper layer).
    pub preview: Vec<(tr_model::Point, tr_model::Point, tr_model::Coord, u8)>,
    /// Status line: length before, with the pattern, target, result.
    pub status: String,
    pub rev: u64,
    /// Wall times of the last preview updates (see [`super::FrameProf`]).
    pub prof: super::FrameProf,
    /// The lengths of the last preview (heads-up display); `None` before the first one.
    pub numbers: Option<TuneNumbers>,
    /// The pattern settings of the last preview (Properties shows the values in use, the keys step from them).
    pub settings: Option<MeanderSettings>,
    /// The smallest space the picked copper allows (width + clearance; a pair: pitch + width + gap).
    pub min_space: tr_model::Coord,
    /// The last preview evaluated every placement it needed (an update that stops at the engine's effort cap is
    /// finished by the next frames at the same cursor).
    pub settled: bool,
    cache: tr_route::tune::TuneCache,
    pair_cache: tr_route::diffpair::PairTuneCache,
    /// The same for the pattern with mitered corners, tried beside arcs that make the members differ.
    pair_mitered_cache: tr_route::diffpair::PairTuneCache,
}

impl TuneState {
    fn new(doc: &str, kind: TuneKind, lb: &LoadedBoard) -> TuneState {
        TuneState {
            doc: doc.to_string(),
            world: tr_route::model::import(lb.board()),
            kind,
            start: None,
            target_mm: 0.0,
            manual_set: false,
            from_net: None,
            preview: Vec::new(),
            status: PICK.into(),
            rev: lb.ed.revision,
            prof: super::FrameProf::default(),
            numbers: None,
            settings: None,
            min_space: 0,
            settled: true,
            cache: Default::default(),
            pair_cache: Default::default(),
            pair_mitered_cache: Default::default(),
        }
    }

    fn drop_pick(&mut self) {
        self.start = None;
        self.preview.clear();
        self.numbers = None;
        self.settled = true;
    }
}

const PICK: &str = "Click a track to tune its length";

fn status_text(st: &TuneStatus) -> String {
    match st {
        TuneStatus::Reached => "target reached".to_string(),
        TuneStatus::Short { missing } => format!("{} short (no room)", mm3(*missing)),
        TuneStatus::Long { excess } => format!(
            "Target length shorter than the current length (by {}) – nothing is added",
            mm3(*excess)
        ),
    }
}

/// [`status_text`] of one net: with the clip off the length may be past the target; a pattern whose bumps have no room
/// to grow cannot take a rest smaller than one more bump.
fn net_status_text(r: &tr_route::tune::TuneResult, ms: &MeanderSettings, clip: bool) -> String {
    match r.status {
        TuneStatus::Short { missing } if !clip => {
            format!("{} short – the pattern ends at the cursor", mm3(missing))
        }
        TuneStatus::Long { excess } if !clip => format!("{} over the target", mm3(excess)),
        TuneStatus::Short { missing } if r.bumps > 0 && missing < ms.smallest_step() => format!(
            "{} short – too little for one more bump (the smallest adds {}) and no bump has room to grow",
            mm3(missing),
            mm3(ms.smallest_step())
        ),
        _ => status_text(&r.status),
    }
}

/// How much the length difference of the two members grows from `base` to `lengths`.
fn added_skew(base: (f64, f64), lengths: (f64, f64)) -> f64 {
    ((lengths.0 - lengths.1).abs() - (base.0 - base.1).abs()).max(0.0)
}

/// Is the pattern with mitered corners the better one: it makes the members differ less and is as near the target?
fn mitered_wins(base: (f64, f64), arcs: &PairTune, mitered: &PairTune, tolerance: f64) -> bool {
    let miss = |t: &PairTune| match t.status {
        TuneStatus::Reached => 0.0,
        TuneStatus::Short { missing } => missing,
        TuneStatus::Long { excess } => excess,
    };
    mitered.bumps > 0
        && miss(mitered) <= miss(arcs) + tolerance
        && added_skew(base, mitered.lengths) + tolerance < added_skew(base, arcs.lengths)
}

/// [`status_text`] of a pair, with what the length alone does not tell: corners other than the ones asked for, and a
/// length difference the pattern adds.
fn pair_status_text(t: &PairTune, base: (f64, f64), ms: &MeanderSettings) -> String {
    let mut text = status_text(&t.status);
    if ms.arcs && t.bumps > 0 && t.arcs.is_empty() {
        text += " – corners mitered, no room for arcs";
    }
    let skew = added_skew(base, t.lengths);
    if skew > ms.tolerance {
        text += &format!(" – the pattern adds {} of skew", mm3(skew));
    }
    text
}

fn track_segs(items: &[tr_route::item::Item]) -> Vec<super::Seg> {
    items
        .iter()
        .filter_map(|it| match it.shape {
            tr_route::item::Shape::Track { a, b, width, layer } => Some((a, b, width, layer)),
            _ => None,
        })
        .collect()
}

/// The pair of a net and the net's partner in it.
fn pair_of(
    board: &tr_model::Board,
    net: tr_model::NetId,
) -> Option<(tr_model::DiffPair, tr_model::NetId)> {
    let dp = board.diff_pair_of(net)?.clone();
    let partner = if dp.positive == net {
        dp.negative
    } else {
        dp.positive
    };
    Some((dp, partner))
}

/// The track of `net` on copper layer `layer` nearest to `at`, within `reach` – the partner member beside a
/// clicked pair track.
fn nearest_track(
    board: &tr_model::Board,
    net: tr_model::NetId,
    layer: u8,
    at: tr_model::Point,
    reach: f64,
) -> Option<u64> {
    board
        .tracks()
        .iter()
        .filter(|t| t.net == Some(net) && t.layer == tr_model::Layer::Copper(layer))
        .map(|t| {
            (
                tr_route::geom::dist_point_seg(at, t.start, t.end),
                tr_model::ObjectId::from(t.id).0,
            )
        })
        .filter(|(d, _)| *d <= reach)
        .min_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)))
        .map(|(_, id)| id)
}

/// What a preview aims at, in terms of the net (pair: mean member) length.
struct Aim {
    target: f64,
    window: Option<(f64, f64)>,
}

/// The target of this frame, or the sentence that says why there is none.
fn aim(
    ts: &TuneState,
    prefs: &TunePrefs,
    board: &tr_model::Board,
    nets: &[tr_model::NetId],
) -> Result<Aim, String> {
    match prefs.target {
        TargetMode::Manual => Ok(Aim {
            target: tr_model::units::mm(ts.target_mm) as f64,
            window: None,
        }),
        TargetMode::FromNet => {
            let net = ts.from_net.ok_or_else(|| {
                "Target From Net: press Esc and click a routed track of the net whose length is the target"
                    .to_string()
            })?;
            // tuning a pair to a pair: the mean of that pair's members
            let target = match pair_of(board, net).filter(|_| ts.kind == TuneKind::Pair) {
                Some((dp, _)) => {
                    (tr_route::model::signal_length(board, dp.positive)
                        + tr_route::model::signal_length(board, dp.negative))
                        / 2.0
                }
                None => tr_route::model::signal_length(board, net),
            };
            Ok(Aim {
                target,
                window: None,
            })
        }
        TargetMode::FromRules => {
            let r =
                target_from_rules(board, nets).map_err(|e| format!("Target From Rules: {e}"))?;
            Ok(Aim {
                target: r.aim(),
                window: Some((r.lo, r.hi)),
            })
        }
    }
}

/// One frame of a tuning command on board `doc`: the first click picks the track (with target From Net: first the
/// net that gives the target), the pattern follows the cursor, a second click commits (one undo step), Esc /
/// right-click drops the pick, a second Esc leaves.
pub(crate) fn frame(
    slot: &mut Option<TuneState>,
    kind: TuneKind,
    prefs: &mut TunePrefs,
    doc: &str,
    lb: &mut LoadedBoard,
    f: &Frame,
) -> Outcome {
    let (click, esc, layer, tol) = (f.click, f.esc, f.layer, f.tol);
    let mut out = Outcome::default();
    let name = kind.name();
    // paused by Tab (Q-010): Properties shows the tool, clicks do nothing
    if slot.as_ref().is_none_or(|t| t.doc != doc || t.kind != kind) {
        *slot = Some(TuneState::new(doc, kind, lb));
    }
    if let Some(ts) = slot.as_mut().filter(|t| t.rev != lb.ed.revision) {
        ts.world = tr_route::model::import(lb.board());
        ts.rev = lb.ed.revision;
        ts.drop_pick();
    }
    let ts = slot.as_mut().expect("session");

    // the pattern keys (rows of `keys.rs`): they step from the values in use
    if f.next_corner {
        prefs.arcs = !prefs.arcs;
        out.messages.push(format!(
            "{name}: corners {}",
            if prefs.arcs { "arcs" } else { "mitered" }
        ));
    }
    if f.toggle_gauge {
        prefs.gauge = !prefs.gauge;
    }
    if let Some(ms) = ts.settings {
        let um = tr_model::units::mm(0.001);
        let step = |v: tr_model::Coord, n: i32| -> tr_model::Coord {
            let k = if n >= 0 { 1.1f64 } else { 0.9f64 }.powi(n.abs());
            ((v as f64 * k / um as f64).round() as tr_model::Coord * um).max(um)
        };
        if f.amp_steps != 0 {
            let v = step(ms.max_amplitude, f.amp_steps).max(ms.min_amplitude);
            prefs.max_amplitude = Some(v);
            out.messages.push(format!(
                "{name}: max amplitude {:.3} mm",
                tr_model::units::to_mm(v)
            ));
        }
        if f.space_steps != 0 {
            let v = step(ms.spacing, f.space_steps).max(ts.min_space);
            prefs.space = Some(v);
            out.messages.push(format!(
                "{name}: space {:.3} mm{}",
                tr_model::units::to_mm(v),
                if v == ts.min_space {
                    " (the smallest: width + clearance)"
                } else {
                    ""
                }
            ));
        }
    }
    if f.miter_steps != 0 {
        let v = (i32::from(prefs.miter_pct) + 5 * f.miter_steps)
            .clamp(0, i32::from(TunePrefs::MAX_MITER));
        prefs.miter_pct = v as u8;
        out.messages.push(format!("{name}: miter {v} %"));
    }

    let raw = f.raw;
    if ts.start.is_none() && click {
        let picked = raw.and_then(|p| {
            let board = lb.board();
            let shown = |l| l == layer || !matches!(l, tr_model::Layer::Copper(_));
            // a string that crosses the track does not hide it
            tr_render::board_pick::pick_board_where(board, p, tol, &shown, &|id| {
                board.kind_of(id) != Some(tr_model::ObjKind::Text)
            })
        });
        let track = picked.and_then(|id| {
            lb.board()
                .tracks()
                .iter()
                .find(|t| tr_model::ObjectId::from(t.id) == id)
                .cloned()
        });
        match (track, raw) {
            // target From Net: the first click names the net
            (Some(t), Some(_)) if prefs.target == TargetMode::FromNet && ts.from_net.is_none() => {
                match t.net {
                    Some(n) => {
                        ts.from_net = Some(n);
                        let l = tr_route::model::signal_length(lb.board(), n);
                        ts.status = format!(
                            "Target = signal length of {} ({}). Click the track to tune",
                            lb.board().net_name(Some(n)).unwrap_or("No Net"),
                            mm3(l)
                        );
                        out.messages.push(format!("{name}: {}", ts.status));
                    }
                    None => {
                        ts.status = format!("{name}: this track has no net – no target length");
                    }
                }
            }
            (Some(t), Some(p)) => pick(ts, kind, prefs, lb.board(), &t, p),
            _ => {
                ts.status = format!("{name}: click on a track");
            }
        }
    } else if let (Some((item, grab, li)), Some(c)) = (ts.start, raw) {
        preview(ts, kind, prefs, lb, item, grab, li, c, click, &mut out);
    }
    if esc {
        if ts.start.is_some() {
            ts.drop_pick();
        } else if ts.from_net.is_some() && prefs.target == TargetMode::FromNet {
            // one step back: the target net is picked again
            ts.from_net = None;
            ts.status =
                "Target From Net: click a routed track of the net whose length is the target"
                    .into();
        } else {
            *slot = None;
            out.leave = true;
            return out;
        }
    }
    out.unsettled = !ts.settled;
    out
}

/// The first click on a track: can it be tuned by this command? Sets `start` (skew tuning: on the shorter member)
/// or the status line that says why not.
fn pick(
    ts: &mut TuneState,
    kind: TuneKind,
    prefs: &TunePrefs,
    board: &tr_model::Board,
    t: &tr_model::Track,
    p: tr_model::Point,
) {
    let name = kind.name();
    let li = match t.layer {
        tr_model::Layer::Copper(i) => i,
        _ => 0,
    };
    let item = tr_model::ObjectId::from(t.id).0;
    let rules = tr_route::model::BoardRules::with_overrides(board, &ts.world);
    let cannot = format!("{name}: this track cannot be tuned (locked or part of a component)");
    // the length the manual target is proposed from, and where the pick lands
    let (now, rule_net, item) = match kind {
        TuneKind::Net => {
            let mut sess = tr_route::tune::TuneSession::new(
                &ts.world,
                &rules,
                MeanderSettings::for_track(t.width, t.width),
                0.0,
            );
            if sess.start(item, p).is_err() {
                ts.status = cannot;
                return;
            }
            let now = match t.net {
                Some(n) => tr_route::model::signal_length(board, n),
                None => sess.base_length().unwrap_or(0.0),
            };
            (now, t.net, item)
        }
        TuneKind::Pair | TuneKind::Skew => {
            let Some((dp, partner)) = t.net.and_then(|n| pair_of(board, n)) else {
                ts.status = format!("{name}: this track's net is not part of a differential pair");
                return;
            };
            let style = tr_route::diffpair::PairStyle::from_rules(board, &dp, li);
            let mut sess = tr_route::diffpair::PairTuneSession::new(
                &ts.world,
                &rules,
                style,
                tr_route::diffpair::pair_meander_settings(&style, MeanderStyle::Accordion),
                0.0,
            );
            match sess.start(item, p) {
                Ok(()) => {}
                // KB-0312: say which pair and which member is missing instead of failing
                Err(tr_route::diffpair::PairTuneError::NoPartner(_)) => {
                    ts.status = format!(
                        "{name}: pair {} has no routed track of {} beside the clicked track – route both members first",
                        dp.name,
                        board.net_name(Some(partner)).unwrap_or("the partner net")
                    );
                    return;
                }
                Err(_) => {
                    ts.status = cannot;
                    return;
                }
            }
            let (own, other) = sess.base_lengths().unwrap_or((0.0, 0.0));
            if kind == TuneKind::Pair {
                let mean = (tr_route::model::signal_length(board, dp.positive)
                    + tr_route::model::signal_length(board, dp.negative))
                    / 2.0;
                (mean, Some(dp.positive), item)
            } else {
                let tolerance = prefs.skew_tolerance as f64;
                if (own - other).abs() <= tolerance {
                    ts.status = format!(
                        "{name}: the members of pair {} differ by {} – within the tolerance {}",
                        dp.name,
                        mm3((own - other).abs()),
                        mm3(tolerance)
                    );
                    return;
                }
                // the bumps go onto the shorter member, whichever was clicked
                let short = if own <= other {
                    Some(item)
                } else {
                    nearest_track(board, partner, li, p, 2.0 * style.pitch() as f64)
                };
                let Some(short) = short else {
                    ts.status = cannot;
                    return;
                };
                (own.min(other), None, short)
            }
        }
    };
    if !ts.manual_set {
        let rule_max = rule_net
            .and_then(|n| board.length_rule(n))
            .map(|(_, max)| max as f64);
        ts.target_mm = match rule_max {
            Some(m) if m > now => tr_model::units::to_mm(m as i64),
            _ => (tr_model::units::to_mm(now as i64) + 2.0).ceil(),
        };
    }
    ts.start = Some((item, p, li));
    ts.settled = true;
}

/// A frame with a picked track and the pointer on the board: the pattern for this cursor, and on a click its commit.
#[allow(clippy::too_many_arguments)]
fn preview(
    ts: &mut TuneState,
    kind: TuneKind,
    prefs: &mut TunePrefs,
    lb: &mut LoadedBoard,
    item: u64,
    grab: tr_model::Point,
    li: u8,
    c: tr_model::Point,
    click: bool,
    out: &mut Outcome,
) {
    let name = kind.name();
    let board = lb.board();
    let rules = tr_route::model::BoardRules::with_overrides(board, &ts.world);
    let Some(track) = board
        .tracks()
        .iter()
        .find(|t| tr_model::ObjectId::from(t.id).0 == item)
        .cloned()
    else {
        ts.drop_pick();
        return;
    };
    let net = track.net;
    let routed = |n: tr_model::NetId| tr_route::model::signal_length(board, n);
    let via_hole = board.defaults().via_hole;
    // the transaction of a click and the line that goes to Messages with it
    let mut tx: Option<tr_route::router::Transaction> = None;
    let mut refused = false;
    match kind {
        TuneKind::Net => {
            let gap = board.clearance_for(
                &tr_model::ObjDesc::new(tr_model::ObjKind::Track, net),
                &tr_model::ObjDesc::new(tr_model::ObjKind::Track, None),
                tr_model::Layer::Copper(li),
            );
            let base = MeanderSettings::for_track(track.width, gap);
            let settings = prefs.settings(base, kind);
            ts.settings = Some(settings);
            ts.min_space = base.spacing;
            let nets: Vec<tr_model::NetId> = net.into_iter().collect();
            let aim = match aim(ts, prefs, board, &nets) {
                Ok(a) => a,
                Err(e) => {
                    ts.status = e;
                    ts.preview.clear();
                    ts.numbers = None;
                    return;
                }
            };
            let mut sess = tr_route::tune::TuneSession::new(&ts.world, &rules, settings, 0.0)
                .with_cache(std::mem::take(&mut ts.cache), ts.rev);
            if sess.start(item, grab).is_err() {
                return;
            }
            let base = sess.base_length().unwrap_or(0.0);
            // the target is the NET's routed length; the engine tunes the clicked chain
            let now = net.map(&routed).unwrap_or(base);
            sess.target = aim.target - (now - base);
            sess.clip_to_target = prefs.clip;
            if let Ok(r) = sess.update(c) {
                ts.preview = track_segs(&r.added);
                let tuned = now - base + r.result.length;
                ts.status = format!(
                    "Length {:.3} mm → {:.3} mm (target {:.3} mm, {} meanders): {}",
                    tr_model::units::to_mm(now as i64),
                    tr_model::units::to_mm(tuned as i64),
                    tr_model::units::to_mm(aim.target as i64),
                    r.result.bumps,
                    net_status_text(&r.result, &settings, prefs.clip)
                );
                ts.numbers = Some(TuneNumbers {
                    now,
                    tuned,
                    target: aim.target,
                    tolerance: settings.tolerance,
                    window: aim.window,
                    members: None,
                    vias: net
                        .map(|n| tr_route::model::via_length(board, n))
                        .unwrap_or(0.0),
                });
            }
            ts.settled = sess.is_settled();
            if click {
                tx = sess.commit();
                refused = tx.is_none();
            }
            ts.cache = sess.take_cache();
        }
        TuneKind::Pair => {
            let Some((dp, _)) = net.and_then(|n| pair_of(board, n)) else {
                ts.drop_pick();
                return;
            };
            let style = tr_route::diffpair::PairStyle::from_rules(board, &dp, li);
            let base = tr_route::diffpair::pair_meander_settings(&style, MeanderStyle::Accordion);
            let settings = prefs.settings(base, kind);
            ts.settings = Some(settings);
            ts.min_space = base.spacing;
            let aim = match aim(ts, prefs, board, &[dp.positive, dp.negative]) {
                Ok(a) => a,
                Err(e) => {
                    ts.status = e;
                    ts.preview.clear();
                    ts.numbers = None;
                    return;
                }
            };
            let (world, rev) = (&ts.world, ts.rev);
            let open = |ms: MeanderSettings, cache| {
                let mut s = tr_route::diffpair::PairTuneSession::new(world, &rules, style, ms, 0.0)
                    .with_cache(cache, rev);
                s.start(item, grab).ok().map(|()| s)
            };
            let Some(mut sess) = open(settings, std::mem::take(&mut ts.pair_cache)) else {
                return;
            };
            // (clicked member, partner) of the tuned chains; the target is the mean ROUTED length of the members
            let (base_a, base_b) = sess.base_lengths().unwrap_or((0.0, 0.0));
            let clicked_p = net == Some(dp.positive);
            let (rp, rn) = (routed(dp.positive), routed(dp.negative));
            let (now, base) = ((rp + rn) / 2.0, (base_a + base_b) / 2.0);
            sess.target = aim.target - (now - base);
            // the pattern for this cursor; a click places what the finished update says
            let tune = |s: &mut tr_route::diffpair::PairTuneSession| {
                let r = s.update(c).cloned();
                if click { s.settle().cloned() } else { r }.ok()
            };
            let base_ab = (base_a, base_b);
            let mut result = tune(&mut sess);
            let mut settled = sess.is_settled();
            // where the round pattern does not fit, separate arcs on both members can make their lengths differ;
            // mitered corners do not
            let mut mitered = None;
            if let Some(arcs) = result
                .as_ref()
                .filter(|r| settings.arcs && added_skew(base_ab, r.lengths) > settings.tolerance)
            {
                let ms = MeanderSettings {
                    arcs: false,
                    ..settings
                };
                if let Some(mut s) = open(ms, std::mem::take(&mut ts.pair_mitered_cache)) {
                    s.target = sess.target;
                    let other = tune(&mut s);
                    settled &= s.is_settled();
                    let better =
                        other.filter(|m| mitered_wins(base_ab, arcs, m, settings.tolerance));
                    let wins = better.is_some();
                    result = better.or(result);
                    mitered = Some((s, wins));
                }
            }
            if let Some(r) = &result {
                ts.preview = track_segs(&r.added);
                let (ta, tb) = r.lengths;
                let (tp, tn) = if clicked_p {
                    (rp - base_a + ta, rn - base_b + tb)
                } else {
                    (rp - base_b + tb, rn - base_a + ta)
                };
                let tuned = (tp + tn) / 2.0;
                ts.status = format!(
                    "Pair {} length {:.3} mm → {:.3} mm (target {:.3} mm, {} meanders): {}",
                    dp.name,
                    tr_model::units::to_mm(now as i64),
                    tr_model::units::to_mm(tuned as i64),
                    tr_model::units::to_mm(aim.target as i64),
                    r.bumps,
                    pair_status_text(r, base_ab, &settings)
                );
                ts.numbers = Some(TuneNumbers {
                    now,
                    tuned,
                    target: aim.target,
                    tolerance: settings.tolerance,
                    window: aim.window,
                    members: Some((tp, tn)),
                    vias: (tr_route::model::via_length(board, dp.positive)
                        + tr_route::model::via_length(board, dp.negative))
                        / 2.0,
                });
            }
            ts.settled = settled;
            if click {
                tx = match &mut mitered {
                    Some((s, true)) => s.commit(),
                    _ => sess.commit(),
                };
                refused = tx.is_none();
            }
            let mitered_cache = mitered.map(|(mut s, _)| s.take_cache());
            ts.pair_cache = sess.take_cache();
            if let Some(cache) = mitered_cache {
                ts.pair_mitered_cache = cache;
            }
        }
        TuneKind::Skew => {
            let Some((dp, _)) = net.and_then(|n| pair_of(board, n)) else {
                ts.drop_pick();
                return;
            };
            let style = tr_route::diffpair::PairStyle::from_rules(board, &dp, li);
            // the members' chain lengths (picked = the shorter one, partner)
            let (own, other) = {
                let mut ps = tr_route::diffpair::PairTuneSession::new(
                    &ts.world,
                    &rules,
                    style,
                    tr_route::diffpair::pair_meander_settings(&style, MeanderStyle::Accordion),
                    0.0,
                );
                if ps.start(item, grab).is_err() {
                    ts.drop_pick();
                    return;
                }
                ps.base_lengths().unwrap_or((0.0, 0.0))
            };
            let tolerance = prefs.skew_tolerance as f64;
            let skew_base = MeanderSettings::for_track(style.width, style.gap);
            ts.min_space = skew_base.spacing;
            let mut settings = prefs.settings(skew_base, kind);
            // half the tolerance for the tuner: the copper is put onto the file grid afterwards
            settings.tolerance = (tolerance / 2.0).max(1.0);
            ts.settings = Some(settings);
            let mut sess = tr_route::tune::TuneSession::new(&ts.world, &rules, settings, other)
                .with_cache(std::mem::take(&mut ts.cache), ts.rev);
            if sess.start(item, grab).is_err() {
                return;
            }
            if let Ok(r) = sess.update(c) {
                ts.preview = track_segs(&r.added);
                let tuned = r.result.length;
                let short_is_p = net == Some(dp.positive);
                ts.status = format!(
                    "Pair {} skew {:.3} mm → {:.3} mm (tolerance {:.3} mm, {} meanders on {}): {}",
                    dp.name,
                    tr_model::units::to_mm((other - own).abs() as i64),
                    tr_model::units::to_mm((other - tuned).abs() as i64),
                    tr_model::units::to_mm(tolerance as i64),
                    r.result.bumps,
                    net.and_then(|n| board.net_name(Some(n)))
                        .unwrap_or("the shorter member"),
                    if (other - tuned).abs() <= tolerance {
                        "within the tolerance".to_string()
                    } else {
                        status_text(&r.result.status)
                    }
                );
                ts.numbers = Some(TuneNumbers {
                    now: own,
                    tuned,
                    target: other,
                    tolerance,
                    window: None,
                    members: Some(if short_is_p {
                        (tuned, other)
                    } else {
                        (other, tuned)
                    }),
                    vias: net
                        .map(|n| tr_route::model::via_length(board, n))
                        .unwrap_or(0.0),
                });
            }
            ts.settled = sess.is_settled();
            if click {
                tx = sess.commit();
                refused = tx.is_none();
            }
            ts.cache = sess.take_cache();
        }
    }
    if !click {
        return;
    }
    match tx {
        Some(tx) => {
            let mut edit = tr_route::model::to_model_edit(&tx, &ts.world, via_hole);
            super::snap_route_edit(&mut edit);
            let blocked = edit
                .removed
                .iter()
                .any(|id| lb.ed.deletable(&[*id]).is_empty());
            if blocked || edit.added.is_empty() {
                out.messages.push(format!("{name}: nothing to apply"));
            } else {
                let line = ts.status.clone();
                lb.ed.edit_with(name, |b| {
                    tr_route::model::apply(&edit, b);
                });
                ts.world = tr_route::model::import(lb.board());
                ts.rev = lb.ed.revision;
                out.messages.push(format!("{name}: {line}"));
                if prefs.target == TargetMode::Manual && kind != TuneKind::Skew {
                    prefs.remember(ts.target_mm);
                }
            }
        }
        None if refused => out
            .messages
            .push(format!("{name}: no meander fits – nothing applied")),
        None => {}
    }
    ts.drop_pick();
}

/// A length field of the form: shows `cur`, returns a typed length inside `range`.
fn length_field(
    ui: &mut egui::Ui,
    (salt, label): (&str, &str),
    cur: &str,
    range: std::ops::RangeInclusive<tr_model::Coord>,
) -> Option<tr_model::Coord> {
    crate::prop_value(ui, salt, cur, label, |t| {
        let max = crate::fmt_num(tr_model::units::to_mm(*range.end()));
        crate::propfield::length_reason(t, tr_model::units::UNITS_PER_MM).and_then(
            crate::propfield::len_check(
                |v| range.contains(&v),
                if *range.start() > 0 {
                    format!("must be above 0 and at most {max}mm")
                } else {
                    format!("must be 0 to {max}mm")
                },
            ),
        )
    })
}

/// The switch beside the target (one net): stop at it, or fill the way to the cursor.
pub(crate) fn clip_switch(ui: &mut egui::Ui, prefs: &mut TunePrefs, kind: TuneKind) {
    if kind == TuneKind::Net {
        ui.checkbox(&mut prefs.clip, "Clip to Target").on_hover_text(
            "On: the pattern stops at the target length. Off: it fills the way from the picked point to the cursor with \
             bumps of the full height and the length may go past the target.",
        );
    }
}

/// The form of a tuning command in Properties while it is paused by Tab (spec §6): PATTERN (every field is a setting
/// the engine uses) and TARGET (Manual with the last values used, From Net, From Rules); skew tuning has its
/// tolerance instead of a target.
pub(crate) fn form(
    ui: &mut egui::Ui,
    slot: &mut Option<TuneState>,
    prefs: &mut TunePrefs,
    kind: TuneKind,
    board: Option<&tr_model::Board>,
) {
    let used = slot.as_ref().and_then(|t| t.settings);
    let mm_text = |v: tr_model::Coord| format!("{}mm", crate::fmt_num(tr_model::units::to_mm(v)));
    crate::inspector_section(ui, "PATTERN");
    ui.horizontal(|ui| {
        for p in TunePattern::ALL {
            ui.radio_value(&mut prefs.pattern, p, p.label());
        }
    });
    ui.checkbox(&mut prefs.arcs, "Arc corners (Space)");
    egui::Grid::new("place_tune_pattern")
        .num_columns(2)
        .show(ui, |ui| {
            ui.label("Max Amplitude");
            let cur = prefs
                .max_amplitude
                .or(used.map(|m| m.max_amplitude))
                .map(mm_text)
                .unwrap_or_else(|| "4 × space".to_string());
            if let Some(v) = length_field(
                ui,
                ("pl_tune_amp", "Max Amplitude"),
                &cur,
                1..=tr_model::units::mm(1000.0),
            ) {
                prefs.max_amplitude = Some(v);
            }
            ui.end_row();
            ui.label("Space");
            let cur = prefs
                .space
                .or(used.map(|m| m.spacing))
                .map(mm_text)
                .unwrap_or_else(|| "width + clearance".to_string());
            if let Some(v) = length_field(
                ui,
                ("pl_tune_space", "Space"),
                &cur,
                1..=tr_model::units::mm(1000.0),
            ) {
                prefs.space = Some(v);
            }
            ui.end_row();
            ui.label("Miter");
            let cur = format!("{}%", prefs.miter_pct);
            if let Some(v) = crate::prop_value(ui, "pl_tune_miter", &cur, "Miter", |t| {
                crate::propfield::count_reason(t, "%", u32::from(TunePrefs::MAX_MITER))
                    .map(|v| v as u8)
            }) {
                prefs.miter_pct = v;
            }
            ui.end_row();
            if kind == TuneKind::Skew {
                ui.label("Skew Tolerance");
                let cur = mm_text(prefs.skew_tolerance);
                if let Some(v) = length_field(
                    ui,
                    ("pl_tune_skew", "Skew Tolerance"),
                    &cur,
                    1..=tr_model::units::mm(100.0),
                ) {
                    prefs.skew_tolerance = v;
                }
                ui.end_row();
            }
        });
    if kind == TuneKind::Skew {
        ui.label("The shorter member gets the bumps until the members differ by no more than the tolerance.");
        return;
    }
    crate::inspector_section(ui, "TARGET");
    ui.horizontal(|ui| {
        for m in TargetMode::ALL {
            ui.radio_value(&mut prefs.target, m, m.label());
        }
    });
    clip_switch(ui, prefs, kind);
    match prefs.target {
        TargetMode::Manual => {
            let mut chosen = None;
            egui::Grid::new("place_tune_props")
                .num_columns(2)
                .show(ui, |ui| {
                    ui.label("Target Length");
                    let cur = slot
                        .as_ref()
                        .map(|t| format!("{}mm", crate::fmt_num(t.target_mm)))
                        .unwrap_or_else(|| "set after a track is picked".to_string());
                    if let Some(v) = length_field(
                        ui,
                        ("pl_tune_len", "Target Length"),
                        &cur,
                        0..=tr_model::units::mm(10000.0),
                    ) {
                        chosen = Some(tr_model::units::to_mm(v));
                    }
                    ui.end_row();
                });
            if !prefs.recent_mm.is_empty() {
                ui.horizontal_wrapped(|ui| {
                    ui.label("Last used");
                    for v in &prefs.recent_mm {
                        if ui
                            .small_button(format!("{} mm", crate::fmt_num(*v)))
                            .clicked()
                        {
                            chosen = Some(*v);
                        }
                    }
                });
            }
            if let (Some(v), Some(ts)) = (chosen, slot.as_mut()) {
                ts.target_mm = v;
                ts.manual_set = true;
            }
        }
        TargetMode::FromNet => {
            let named = slot
                .as_ref()
                .and_then(|t| t.from_net)
                .zip(board)
                .map(|(n, b)| {
                    format!(
                        "Target net {} – signal length {}",
                        b.net_name(Some(n)).unwrap_or("No Net"),
                        mm3(tr_route::model::signal_length(b, n))
                    )
                });
            match named {
                Some(t) => {
                    ui.label(t);
                    if ui.button("Pick another net").clicked() {
                        if let Some(ts) = slot.as_mut() {
                            ts.from_net = None;
                            ts.drop_pick();
                        }
                    }
                }
                None => {
                    ui.label("The next click on a routed track names the net whose length is the target.");
                }
            }
        }
        TargetMode::FromRules => {
            // the window of the picked net (pair: both members), read from the rules now
            let nets = slot.as_ref().zip(board).and_then(|(t, b)| {
                let (item, _, _) = t.start?;
                let net = b
                    .tracks()
                    .iter()
                    .find(|x| tr_model::ObjectId::from(x.id).0 == item)?
                    .net?;
                Some(match pair_of(b, net).filter(|_| kind == TuneKind::Pair) {
                    Some((dp, _)) => vec![dp.positive, dp.negative],
                    None => vec![net],
                })
            });
            match (nets, board) {
                (Some(nets), Some(b)) => match target_from_rules(b, &nets) {
                    Ok(r) => {
                        ui.label(if r.hi.is_finite() {
                            format!("Allowed {} … {}", mm3(r.lo), mm3(r.hi))
                        } else {
                            format!("At least {}", mm3(r.lo))
                        });
                        ui.label(r.what);
                    }
                    Err(e) => {
                        ui.label(format!("No target: {e}"));
                    }
                },
                _ => {
                    ui.label("The window comes from the Length and Matched Lengths rules of the picked net.");
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_pattern_form_maps_onto_the_engine_settings() {
        let base = MeanderSettings::for_track(tr_model::units::mm(0.2), tr_model::units::mm(0.2));
        let mut p = TunePrefs::default();
        let ms = p.settings(base, TuneKind::Net);
        assert_eq!(ms.style, MeanderStyle::Accordion);
        assert_eq!(ms.spacing, base.spacing);
        assert_eq!(ms.max_amplitude, 4 * base.spacing);
        assert_eq!(ms.chamfer, base.spacing * 33 / 100);
        assert!(!ms.arcs);
        p.pattern = TunePattern::Trombone;
        p.arcs = true;
        p.space = Some(tr_model::units::mm(1.0));
        p.max_amplitude = Some(tr_model::units::mm(3.0));
        p.miter_pct = 80; // clamped to 50
        let ms = p.settings(base, TuneKind::Net);
        assert_eq!(ms.style, MeanderStyle::Trombone);
        assert_eq!(ms.spacing, tr_model::units::mm(1.0));
        assert_eq!(ms.min_amplitude, tr_model::units::mm(1.0));
        assert_eq!(ms.max_amplitude, tr_model::units::mm(3.0));
        assert_eq!(ms.chamfer, tr_model::units::mm(0.5));
        assert!(ms.arcs);
        assert!(p.settings(base, TuneKind::Pair).arcs);
        assert!(p.settings(base, TuneKind::Skew).arcs);
        // skew bumps are small unless the user asks for more
        let d = TunePrefs::default().settings(base, TuneKind::Skew);
        assert_eq!(
            (d.min_amplitude, d.max_amplitude),
            (base.spacing / 2, 3 * base.spacing / 2)
        );
        // never tighter than the engine's own smallest space, never an amplitude under the space
        p.space = Some(1);
        p.max_amplitude = Some(1);
        let ms = p.settings(base, TuneKind::Net);
        assert_eq!(ms.spacing, base.spacing);
        assert_eq!(ms.max_amplitude, base.spacing);
    }

    #[test]
    fn a_pair_says_what_its_length_does_not_tell() {
        let mm = |v: f64| tr_model::units::mm(v) as f64;
        let ms = MeanderSettings {
            arcs: true,
            tolerance: mm(0.005),
            ..MeanderSettings::for_track(tr_model::units::mm(0.254), tr_model::units::mm(0.254))
        };
        let tune = |lengths, status| PairTune {
            p: Vec::new(),
            n: Vec::new(),
            lengths,
            status,
            bumps: 3,
            removed: Vec::new(),
            added: Vec::new(),
            arcs: Vec::new(),
            shoved_chains: 0,
            shove: Default::default(),
            shove_attempts: 0,
        };
        let base = (mm(20.0), mm(20.1));
        let uneven = tune((mm(23.0), mm(23.3)), TuneStatus::Reached);
        let even = tune((mm(23.1), mm(23.2)), TuneStatus::Reached);
        assert!(pair_status_text(&uneven, base, &ms).ends_with("the pattern adds 0.200 mm of skew"));
        assert!(!pair_status_text(&even, base, &ms).contains("skew"));
        assert!(mitered_wins(base, &uneven, &even, ms.tolerance));
        assert!(!mitered_wins(base, &even, &uneven, ms.tolerance));
        // the target comes first: an even pair that stays short does not replace one that reaches it
        let short = tune(even.lengths, TuneStatus::Short { missing: mm(0.5) });
        assert!(!mitered_wins(base, &uneven, &short, ms.tolerance));
    }

    #[test]
    fn the_last_five_manual_targets_are_kept_newest_first() {
        let mut p = TunePrefs::default();
        for v in [10.0, 12.0, 10.0, 14.0, 16.0, 18.0, 20.0] {
            p.remember(v);
        }
        assert_eq!(p.recent_mm, vec![20.0, 18.0, 16.0, 14.0, 10.0]);
    }

    #[test]
    fn a_rule_window_aims_at_its_middle() {
        let r = RuleTarget {
            lo: 10.0,
            hi: 20.0,
            what: String::new(),
        };
        assert_eq!(r.aim(), 15.0);
        let r = RuleTarget {
            lo: 10.0,
            hi: f64::INFINITY,
            what: String::new(),
        };
        assert_eq!(r.aim(), 10.0);
    }
}
