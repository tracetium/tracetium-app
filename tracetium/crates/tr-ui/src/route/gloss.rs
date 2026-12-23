//! Tools › Gloss Selected / Retrace Selected (Q-051 spec §5): the selected free tracks of a board are improved in
//! place. Gloss replaces every selected run between its two ends by a shorter clean path (width kept); Retrace keeps
//! the path and sets the width the Width rule asks for, as far as it fits. One undo step each; what was skipped and
//! why goes to Messages. The engine is tr-route `gloss` – this module maps the selection onto it and the result back.
use crate::project::LoadedBoard;
use tr_route::gloss::{Effort, GlossResult, GlossSettings, RetraceNote, Skip, WidthTarget};

/// Which width Retrace Selected gives a route (the reference's Set Width).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum SetWidth {
    /// The Width rule's preferred value.
    #[default]
    Preferred,
    Min,
    Max,
    /// The width the route has (Retrace then changes nothing – for symmetry with the reference's list).
    Current,
    /// [`GlossPrefs::custom_width`], kept inside the rule's minimum … maximum.
    Custom,
}

impl SetWidth {
    pub const ALL: [SetWidth; 5] = [
        SetWidth::Preferred,
        SetWidth::Min,
        SetWidth::Max,
        SetWidth::Current,
        SetWidth::Custom,
    ];
    pub fn label(self) -> &'static str {
        match self {
            SetWidth::Preferred => "Rule Preferred",
            SetWidth::Min => "Rule Minimum",
            SetWidth::Max => "Rule Maximum",
            SetWidth::Current => "Current",
            SetWidth::Custom => "Custom",
        }
    }
}

/// Tools › Gloss And Retrace Options – kept with the placement defaults (`placement.json`).
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct GlossPrefs {
    /// Effort Weak: corner cutting along the old path only (default: Strong).
    pub weak: bool,
    /// A U-turn tighter than this × track width is not created.
    pub miter_ratio: f32,
    pub set_width: SetWidth,
    /// Width of [`SetWidth::Custom`]; `None` = the rule's preferred value.
    pub custom_width: Option<tr_model::Coord>,
    /// Hugging Style Rounded (Q-102): the corners of every processed run get tangent arcs (default 45 Degree).
    pub rounded: bool,
    /// Pad Entry Stability 0 (Off) … 10 (Max): a centred entry into a pad keeps this many tenths of its first
    /// segment (only with 45 Degree hugging).
    pub entry_stability: u8,
    /// Retrace of a differential pair (both members selected): Set Diff Pair Gap.
    pub set_gap: SetWidth,
    /// Gap of [`GlossPrefs::set_gap`] Custom; `None` = the rule's preferred gap.
    pub custom_gap: Option<tr_model::Coord>,
}

impl Default for GlossPrefs {
    fn default() -> Self {
        GlossPrefs {
            weak: false,
            miter_ratio: 2.0,
            set_width: SetWidth::default(),
            custom_width: None,
            rounded: false,
            entry_stability: 0,
            set_gap: SetWidth::default(),
            custom_gap: None,
        }
    }
}

impl GlossPrefs {
    pub fn settings(&self) -> GlossSettings {
        GlossSettings {
            effort: if self.weak {
                Effort::Weak
            } else {
                Effort::Strong
            },
            miter_ratio: if self.miter_ratio.is_finite() {
                f64::from(self.miter_ratio.clamp(0.0, 10.0))
            } else {
                2.0
            },
            rounded: self.rounded,
            entry_stability: self.entry_stability.min(10),
            ..GlossSettings::default()
        }
    }
}

/// What a command did: the summary (status bar + Messages) and one line per kind of thing it left alone.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct GlossReport {
    pub summary: String,
    pub notes: Vec<String>,
    /// Sections changed (0 = no undo step was made).
    pub changed: usize,
    /// Per line of `notes`: the objects it is about (the Messages row zooms to them – Q-102 clickable messages).
    pub note_objects: Vec<Vec<tr_model::ObjectId>>,
    /// The objects of the summary line (the changed copper).
    pub summary_objects: Vec<tr_model::ObjectId>,
}

fn mm(v: f64) -> String {
    format!("{:.3} mm", v / tr_model::units::UNITS_PER_MM as f64)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Cmd {
    Gloss,
    Retrace,
}

impl Cmd {
    fn name(self) -> &'static str {
        match self {
            Cmd::Gloss => "Gloss Selected",
            Cmd::Retrace => "Retrace Selected",
        }
    }
}

fn pick(
    prefs_pick: SetWidth,
    r: tr_model::Range3,
    cur: tr_model::Coord,
    custom: Option<tr_model::Coord>,
) -> tr_model::Coord {
    match prefs_pick {
        SetWidth::Preferred => r.preferred,
        SetWidth::Min => r.min,
        SetWidth::Max => r.max,
        SetWidth::Current => cur,
        SetWidth::Custom => custom.unwrap_or(r.preferred).clamp(r.min, r.max.max(r.min)),
    }
}

/// Sweep of a board arc in degrees (0 … 360).
fn sweep(a: &tr_model::Arc) -> f64 {
    let s = (a.end_angle - a.start_angle).rem_euclid(360.0);
    if s == 0.0 {
        360.0
    } else {
        s
    }
}

fn run(
    cmd: Cmd,
    lb: &mut LoadedBoard,
    selection: &mut Vec<tr_model::ObjectId>,
    prefs: &GlossPrefs,
) -> GlossReport {
    let name = cmd.name();
    let board = lb.board();
    let tracks: Vec<tr_route::item::ItemId> = selection
        .iter()
        .filter(|o| board.track(tr_model::TrackId(o.0)).is_some())
        .map(|o| tr_route::model::item_of(*o))
        .collect();
    let arcs: Vec<tr_model::ObjectId> = selection
        .iter()
        .copied()
        .filter(|o| board.arc(tr_model::ArcId(o.0)).is_some())
        .collect();
    let mut rep = GlossReport::default();
    let note = |rep: &mut GlossReport, text: String, objs: Vec<tr_model::ObjectId>| {
        rep.notes.push(text);
        rep.note_objects.push(objs);
    };
    if tracks.is_empty() && (cmd == Cmd::Gloss || arcs.is_empty()) {
        rep.summary = format!("{name}: select the tracks of a route first");
        if !arcs.is_empty() {
            note(
                &mut rep,
                format!(
                    "[Info] {name}: arcs are kept as they are ({} skipped)",
                    arcs.len()
                ),
                arcs.clone(),
            );
        }
        return rep;
    }
    let world = tr_route::model::import(board);
    // Retrace: the chords of the selected arcs go in too (each arc is a section of its own)
    let mut given = tracks.clone();
    if cmd == Cmd::Retrace && !arcs.is_empty() {
        for it in world.iter() {
            if world
                .origin(it.id)
                .is_some_and(|o| o.0 != it.id && arcs.contains(&o))
            {
                given.push(it.id);
            }
        }
    }
    let res: GlossResult = {
        let rules = tr_route::model::BoardRules::with_overrides(board, &world);
        let pair_style = |n: tr_route::item::NetId, layer: u8| {
            tr_route::item::model_net(n)
                .and_then(|n| board.diff_pair_of(n))
                .map(|p| {
                    (
                        p,
                        tr_route::diffpair::PairStyle::from_rules(board, p, layer),
                    )
                })
        };
        match cmd {
            Cmd::Gloss => {
                let entry = |p: tr_route::geom::Pt, net: tr_route::item::NetId, layer: u8| {
                    let net = tr_route::item::model_net(net)?;
                    board
                        .pads()
                        .iter()
                        .find(|pad| {
                            pad.net == Some(net)
                                && tr_model::units::dist2(pad.position, p) <= 10_000_000_000
                                && pad.shape_on(layer, board.copper_count()).is_some()
                        })
                        .map(|pad| tr_route::gloss::PadEntry {
                            centre: pad.position,
                            angle: pad.rotation,
                        })
                };
                let pair_of =
                    |n: tr_route::item::NetId, layer: u8| pair_style(n, layer).map(|x| x.1);
                tr_route::gloss::gloss_with(
                    &world,
                    &rules,
                    &tracks,
                    &prefs.settings(),
                    &|_| false,
                    &entry,
                    &pair_of,
                )
            }
            Cmd::Retrace => {
                let width_for = |net: tr_route::item::NetId, layer: u8, cur: tr_model::Coord| {
                    let r = board.width_rule(
                        tr_route::item::model_net(net),
                        tr_model::Layer::Copper(layer),
                    );
                    let target = pick(
                        prefs.set_width,
                        tr_model::Range3 {
                            min: r.min,
                            preferred: r.preferred,
                            max: r.max,
                        },
                        cur,
                        prefs.custom_width,
                    );
                    Some(WidthTarget { min: r.min, target })
                };
                // a pair: width from Set Width and gap from Set Diff Pair Gap, both of the Differential Pairs
                // Routing rule (the present width / gap for Current)
                let pair_for = |n: tr_route::item::NetId, layer: u8| {
                    let (p, mut st) = pair_style(n, layer)?;
                    if let Some(tr_model::RuleKind::DiffPair { width, gap, .. }) =
                        board.diff_pair_rule(p).map(|r| &r.kind)
                    {
                        let cur_w = board
                            .tracks()
                            .iter()
                            .find(|t| {
                                t.net == Some(p.positive)
                                    && t.layer == tr_model::Layer::Copper(layer)
                            })
                            .map_or(st.width, |t| t.width);
                        st.width = pick(prefs.set_width, *width, cur_w, prefs.custom_width);
                        st.gap = pick(prefs.set_gap, *gap, st.gap, prefs.custom_gap);
                    }
                    Some(st)
                };
                tr_route::gloss::retrace_with(
                    &world,
                    &rules,
                    &given,
                    &width_for,
                    &|_| false,
                    true,
                    &pair_for,
                )
            }
        }
    };
    let origin = |id: tr_route::item::ItemId| world.origin(id);
    // what was left alone, one line per kind (each row zooms to the objects it names)
    let of_kind = |k: Skip| -> Vec<tr_model::ObjectId> {
        let mut v: Vec<tr_model::ObjectId> = res
            .skipped
            .iter()
            .filter(|s| s.1 == k)
            .filter_map(|s| origin(s.0))
            .collect();
        v.sort_unstable();
        v.dedup();
        v
    };
    for (k, text) in [
        (
            Skip::Immovable,
            "skipped immovable track(s) – locked, part of a component or of a polygon pour",
        ),
        (
            Skip::NotOctilinear,
            "skipped track(s) that are not at a multiple of 45°",
        ),
        (
            Skip::Branch,
            "skipped track(s) with other copper of the net attached to their inside",
        ),
    ] {
        let objs = of_kind(k);
        if !objs.is_empty() {
            note(
                &mut rep,
                format!("[Info] {name}: {text} ({})", objs.len()),
                objs,
            );
        }
    }
    let mut skipped_arcs = 0;
    if cmd == Cmd::Gloss && !arcs.is_empty() {
        // the reference glosses no arc; one over 180° is named on its own ("reflex angle")
        let (reflex, kept): (Vec<tr_model::ObjectId>, Vec<tr_model::ObjectId>) =
            arcs.iter().partition(|o| {
                board
                    .arc(tr_model::ArcId(o.0))
                    .is_some_and(|a| sweep(a) > 180.0)
            });
        if !kept.is_empty() {
            note(
                &mut rep,
                format!(
                    "[Info] {name}: arcs are kept as they are ({} skipped)",
                    kept.len()
                ),
                kept.clone(),
            );
        }
        if !reflex.is_empty() {
            note(
                &mut rep,
                format!(
                    "[Info] {name}: skipped reflex angle – arc(s) over 180° ({})",
                    reflex.len()
                ),
                reflex.clone(),
            );
        }
        skipped_arcs = arcs.len();
    }
    let net_name = |n: tr_route::item::NetId| {
        board
            .net_name(tr_route::item::model_net(n))
            .unwrap_or("No Net")
            .to_string()
    };
    for s in &res.sections {
        let Some(nt) = s.note else { continue };
        let w = |c: tr_model::Coord| mm(c as f64);
        let mut objs: Vec<tr_model::ObjectId> = s.ids.iter().filter_map(|i| origin(*i)).collect();
        objs.dedup();
        let text = match (nt, s.pair) {
            (RetraceNote::NoRoom, true) => format!(
                "[Warning] {name}: {} – the pair keeps its width and gap (members not zipped, or no room for the rule gap)",
                net_name(s.net)
            ),
            (RetraceNote::NoRule, _) => format!(
                "[Warning] {name}: {} has no applicable Width rule (width kept)",
                net_name(s.net)
            ),
            (RetraceNote::BelowMinimum, _) => format!(
                "[Warning] {name}: {} – pre-existing Min Width violation ({}); no room for the rule width (width kept)",
                net_name(s.net),
                w(s.width_before)
            ),
            (RetraceNote::Reduced, _) => format!(
                "[Warning] {name}: {} – no room for the rule width, {} used",
                net_name(s.net),
                w(s.width_after)
            ),
            (RetraceNote::NoRoom, false) => format!(
                "[Warning] {name}: {} – no room for the rule width (width {} kept)",
                net_name(s.net),
                w(s.width_before)
            ),
        };
        note(&mut rep, text, objs);
    }
    let skipped = res.skipped.len() + skipped_arcs;
    let changed = res.changed();
    let same = res.sections.len() - changed;
    let mut edit = tr_route::model::to_model_edit(&res.tx, &world, 0);
    super::snap_route_edit(&mut edit);
    // pieces of a few nanometres (pair joins) vanish on the file grid
    edit.added.retain(
        |c| !matches!(c, tr_route::model::NewCopper::Track { start, end, .. } if start == end),
    );
    let blocked = edit
        .removed
        .iter()
        .filter(|id| lb.ed.deletable(&[**id]).is_empty())
        .count();
    if blocked > 0 {
        rep.summary = format!(
            "{name}: {blocked} object(s) cannot be replaced by the board editor (part of a component / pour) – nothing changed"
        );
        return rep;
    }
    // retraced arcs keep their object: only the width changes
    let arc_widths: Vec<(tr_model::ArcId, tr_model::Coord)> = res
        .arc_widths
        .iter()
        .filter_map(|(id, w)| origin(*id).map(|o| (tr_model::ArcId(o.0), super::on_file_grid(*w))))
        .filter(|(a, w)| board.arc(*a).is_some_and(|x| x.width != *w))
        .collect();
    let plural = |n: usize, one: &str, many: &str| {
        if n == 1 {
            format!("1 {one}")
        } else {
            format!("{n} {many}")
        }
    };
    let tail = |same_text: &str| {
        let mut t = String::new();
        if same > 0 {
            t.push_str(&format!(", {same} {same_text}"));
        }
        if skipped > 0 {
            t.push_str(&format!(", {skipped} skipped"));
        }
        t
    };
    let pairs = res.sections.iter().filter(|s| s.changed && s.pair).count() / 2;
    let pair_text = if pairs > 0 {
        format!(" ({} as differential pair(s))", pairs)
    } else {
        String::new()
    };
    rep.summary = match cmd {
        Cmd::Gloss => {
            let saved: f64 = res.sections.iter().map(|s| s.before - s.after).sum();
            let fewer: usize = res
                .sections
                .iter()
                .map(|s| s.corners_before.saturating_sub(s.corners_after))
                .sum();
            let arcs_made: usize = res.sections.iter().map(|s| s.arcs).sum();
            let rounded = if arcs_made > 0 {
                format!(", {} rounded", plural(arcs_made, "corner", "corners"))
            } else {
                String::new()
            };
            format!(
                "{name}: {}{pair_text} shorter by {}, {} fewer{rounded}{}",
                plural(changed, "section", "sections"),
                mm(saved.max(0.0)),
                plural(fewer, "corner", "corners"),
                tail("already clean")
            )
        }
        Cmd::Retrace => {
            let mut widths: Vec<tr_model::Coord> = res
                .sections
                .iter()
                .filter(|s| s.changed)
                .map(|s| s.width_after)
                .collect();
            widths.sort_unstable();
            widths.dedup();
            let to = match widths.as_slice() {
                [] => String::new(),
                [w] => format!(" set to {}", mm(*w as f64)),
                [a, .., b] => format!(" set to {} … {}", mm(*a as f64), mm(*b as f64)),
            };
            format!(
                "{name}: {}{pair_text}{to}{}",
                plural(changed, "section", "sections"),
                tail("unchanged")
            )
        }
    };
    if changed == 0 || (edit.added.is_empty() && edit.removed.is_empty() && arc_widths.is_empty()) {
        return rep;
    }
    let removed: std::collections::BTreeSet<tr_model::ObjectId> =
        edit.removed.iter().copied().collect();
    let added = lb.ed.edit_with(name, |b| {
        for (a, w) in &arc_widths {
            if let Some(x) = b.arc_mut(*a) {
                x.width = *w;
            }
        }
        tr_route::model::apply(&edit, b)
    });
    // the changed routes stay selected: the new tracks take the place of the replaced ones
    selection.retain(|o| !removed.contains(o));
    rep.summary_objects = added.clone();
    rep.summary_objects
        .extend(arc_widths.iter().map(|(a, _)| tr_model::ObjectId::from(*a)));
    selection.extend(added);
    rep.changed = changed;
    rep
}

/// Tools › Gloss Selected on a loaded board with its selection.
pub fn gloss_selected(
    lb: &mut LoadedBoard,
    selection: &mut Vec<tr_model::ObjectId>,
    prefs: &GlossPrefs,
) -> GlossReport {
    run(Cmd::Gloss, lb, selection, prefs)
}

/// Tools › Retrace Selected on a loaded board with its selection.
pub fn retrace_selected(
    lb: &mut LoadedBoard,
    selection: &mut Vec<tr_model::ObjectId>,
    prefs: &GlossPrefs,
) -> GlossReport {
    run(Cmd::Retrace, lb, selection, prefs)
}

impl crate::TracetiumApp {
    fn gloss_command(&mut self, doc: &str, retrace: bool) -> GlossReport {
        let prefs = self.board_defaults.gloss;
        let Some(p) = self.project.as_mut() else {
            return GlossReport::default();
        };
        let mut sel = p.board_selection.get(doc).cloned().unwrap_or_default();
        let Some(Ok(lb)) = p.boards.get_mut(doc) else {
            return GlossReport::default();
        };
        let rep = if retrace {
            retrace_selected(lb, &mut sel, &prefs)
        } else {
            gloss_selected(lb, &mut sel, &prefs)
        };
        if rep.changed > 0 {
            lb.refresh();
            p.board_selection.insert(doc.to_string(), sel);
        }
        // Q-102: every line is a Messages row that zooms to the objects it names
        let board = lb.board();
        let target = |objs: &[tr_model::ObjectId]| -> Option<crate::messages::Target> {
            let mut bbox = tr_model::units::Rect::EMPTY;
            for id in objs {
                bbox = bbox.union(tr_render::board_pick::object_box(board, *id));
            }
            (!objs.is_empty() && !bbox.is_empty()).then(|| crate::messages::Target::Board {
                doc: doc.to_string(),
                at: bbox.center(),
                bbox,
                layer: None,
                objects: objs.to_vec(),
            })
        };
        let mut lines: Vec<crate::messages::Message> = Vec::new();
        for (i, n) in rep.notes.iter().enumerate() {
            let t = rep.note_objects.get(i).and_then(|o| target(o));
            lines.push(crate::messages::Message {
                text: n.clone(),
                target: t,
            });
        }
        if !rep.summary.is_empty() {
            lines.push(crate::messages::Message {
                text: rep.summary.clone(),
                target: target(&rep.summary_objects),
            });
        }
        for m in lines {
            self.push_message_at(m);
        }
        rep
    }

    /// Tools › Gloss Selected (Ctrl+Alt+G) on board `doc`.
    pub fn gloss_selected(&mut self, doc: &str) -> GlossReport {
        self.gloss_command(doc, false)
    }

    /// Tools › Retrace Selected on board `doc`.
    pub fn retrace_selected(&mut self, doc: &str) -> GlossReport {
        self.gloss_command(doc, true)
    }
}
