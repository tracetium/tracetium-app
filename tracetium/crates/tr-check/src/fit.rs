//! Does new copper fit? – the question of every command that places tracks and vias by itself (Fanout, via stitching).
//!
//! There is no second clearance calculation here. A [`Fit`] keeps a scratch copy of the board with the online check
//! ([`OnlineState`]) and tries the new objects on it: they fit when the check reports nothing it did not report before.
//! So clearance to foreign copper, keep-outs, the board outline and cutouts, holes, widths, via sizes, silkscreen and
//! every other checked rule count exactly as they do in the design rule check the user runs afterwards.
//!
//! * Poured copper is no obstacle: pours give way when they are poured again. The caller pours them again in the same
//!   undo step ([`Fit::pours_hit`] names them), or tells the user that they are out of date.
//! * Net Antennae is not counted: a stub that waits for its route is an antenna by definition.
//! * The checks that only the batch check has (mask slivers, acute angles, differential pairs, …) look at the whole
//!   board and are asked once for a finished plan: [`Fit::batch_findings`].

use crate::batch::{run_batch, BatchOptions};
use crate::online::{online_types, OnlineState};
use crate::violation::Violation;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::AtomicBool;
use tr_model::{Board, BoardBuilder, Coord, ObjectId, PolygonId, Rect, RuleKind, RuleType};

/// Batch-only checks that new tracks and vias can fail (Un-Routed Net cannot get worse by them). Differential Pairs
/// Routing is one of them: a stub is copper of a pair net, so its width, the gap to the partner and the length it runs
/// without the partner are checked.
const BATCH_TYPES: [RuleType; 5] = [
    RuleType::MinimumSolderMaskSliver,
    RuleType::AcuteAngle,
    RuleType::SmdNeckDown,
    RuleType::SmdToPlane,
    RuleType::DiffPairsRouting,
];

/// The widest gap an enabled Clearance rule of `board` asks for.
fn widest_clearance(board: &Board) -> Coord {
    let gap = |r: &tr_model::Rule| match r.kind {
        RuleKind::Clearance { gap } if r.enabled => Some(gap),
        _ => None,
    };
    board
        .rules()
        .iter()
        .filter_map(gap)
        .max()
        .unwrap_or(0)
        .max(0)
}

/// The scratch board new copper is tried on. See the module text.
pub struct Fit {
    board: Board,
    state: OnlineState,
    types: BTreeSet<RuleType>,
    /// Batch-only findings of the board before anything was tried, by [`key`].
    before: Option<BTreeMap<Key, usize>>,
}

/// What makes two findings the same one although their measured value changed.
type Key = (Option<RuleType>, String, Vec<ObjectId>);

fn key(v: &Violation) -> Key {
    let mut o = v.objects.clone();
    o.sort_unstable();
    (v.rule_type.clone(), format!("{:?}", v.detail), o)
}

impl Fit {
    /// A scratch copy of `board`. The board itself is never changed.
    pub fn new(board: &Board) -> Fit {
        let mut b = BoardBuilder::from_board(board.clone());
        let poured: Vec<PolygonId> = board
            .polygons()
            .iter()
            .filter(|p| p.fill.is_some())
            .map(|p| p.id)
            .collect();
        for id in poured {
            if let Some(p) = b.polygon_mut(id) {
                p.fill = None;
            }
        }
        // the copper a hatched or outline-only pour of the file keeps as tracks gives way too
        let lines: Vec<_> = board
            .tracks()
            .iter()
            .filter(|t| t.pour.is_some())
            .map(|t| t.id)
            .collect();
        for id in lines {
            b.remove(id);
        }
        let board = b.build();
        let types: BTreeSet<RuleType> = online_types()
            .filter(|t| *t != RuleType::NetAntennae)
            .collect();
        let state = OnlineState::new(&board, &types);
        Fit {
            board,
            state,
            types,
            before: None,
        }
    }

    /// The scratch board with everything that was kept so far.
    pub fn board(&self) -> &Board {
        &self.board
    }

    /// Try the objects `f` adds. They stay on the scratch board when the check reports nothing new, else the scratch
    /// board is as before and the new findings are returned.
    pub fn try_add<R>(
        &mut self,
        f: impl FnOnce(&mut BoardBuilder) -> R,
    ) -> Result<R, Vec<Violation>> {
        let mut b = BoardBuilder::from_board(self.board.clone());
        let r = f(&mut b);
        let changes = b.take_changes();
        let next = b.build();
        let d = self.state.update(&next, Some(&changes), &self.types);
        // a finding whose measured value changed is listed as removed and added: it is not new
        let mut old: BTreeMap<Key, usize> = BTreeMap::new();
        for v in &d.removed {
            *old.entry(key(v)).or_default() += 1;
        }
        let new: Vec<Violation> = d
            .added
            .into_iter()
            .filter(|v| match old.get_mut(&key(v)) {
                Some(n) if *n > 0 => {
                    *n -= 1;
                    false
                }
                _ => true,
            })
            .collect();
        if new.is_empty() {
            self.board = next;
            return Ok(r);
        }
        self.state.update(&self.board, Some(&changes), &self.types);
        Err(new)
    }

    /// Take objects that were kept off the scratch board again.
    pub fn take_back(&mut self, ids: &[ObjectId]) {
        let mut b = BoardBuilder::from_board(self.board.clone());
        for id in ids {
            b.remove(*id);
        }
        let changes = b.take_changes();
        self.board = b.build();
        self.state.update(&self.board, Some(&changes), &self.types);
    }

    /// Findings of the batch-only checks that the scratch board has and the board it came from (`original`) did not
    /// have. Looks at the whole board.
    pub fn batch_findings(&mut self, original: &Board) -> Vec<Violation> {
        let run = |b: &Board| {
            let opts = BatchOptions {
                types: BATCH_TYPES
                    .into_iter()
                    .filter(|t| original.rules_of_type(t).iter().any(|r| r.enabled))
                    .collect(),
                stop_after: 0,
                polygon_necks: false,
                ..BatchOptions::default()
            };
            if opts.types.is_empty() {
                return Vec::new();
            }
            run_batch(b, &opts, &AtomicBool::new(false), &mut |_| {}).violations
        };
        let now = run(&self.board);
        if now.is_empty() {
            return now;
        }
        let before = self.before.get_or_insert_with(|| {
            let mut m = BTreeMap::new();
            for v in run(original) {
                *m.entry(key(&v)).or_default() += 1;
            }
            m
        });
        let mut left = before.clone();
        now.into_iter()
            .filter(|v| match left.get_mut(&key(v)) {
                Some(n) if *n > 0 => {
                    *n -= 1;
                    false
                }
                _ => true,
            })
            .collect()
    }

    /// The poured polygons of `after` whose outline box comes nearer to the objects `ids` on their layer than the widest
    /// clearance of the board: their copper is out of date once the objects are placed. An object next to a pour takes
    /// copper from it without lying inside its outline, and which rule holds between the two is not asked here: a pour
    /// too many is poured again and comes out the same.
    pub fn pours_hit(after: &Board, ids: &[ObjectId]) -> Vec<PolygonId> {
        let n = after.copper_count();
        let margin = widest_clearance(after);
        let boxes: Vec<(u8, u8, Rect)> = ids
            .iter()
            .filter_map(|id| {
                let on = |l: tr_model::Layer| match l {
                    tr_model::Layer::Copper(i) => Some((i, i)),
                    _ => None,
                };
                if let Some(t) = after.track(tr_model::TrackId(id.0)) {
                    let (a, b) = on(t.layer)?;
                    return Some((a, b, t.bbox()));
                }
                if let Some(v) = after.via(tr_model::ViaId(id.0)) {
                    return Some((v.from.min(v.to), v.from.max(v.to).min(n), v.bbox()));
                }
                None
            })
            .collect();
        after
            .polygons()
            .iter()
            .filter(|p| p.fill.is_some() && !p.shelved)
            .filter(|p| {
                let tr_model::Layer::Copper(l) = p.layer else {
                    return false;
                };
                let area = p.outline.bbox();
                boxes
                    .iter()
                    .any(|(a, b, r)| *a <= l && l <= *b && r.inflate(margin).intersects(&area))
            })
            .map(|p| p.id)
            .collect()
    }
}
