//! Structural diff between two [`McadSnapshot`]s (`Q-237` Step 1/4).
//!
//! Computes exact changes across board occurrences (added, removed, transform
//! moved, board geometry changed, placed parts / 3D models added, removed or
//! updated) and 3D harness segments on save or `git pull`.

use crate::snapshot::{
    HarnessSegment3d, McadBoardEntry, McadPlacedPart, McadSnapshot, McadWarning,
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Structural difference between an older (`before`) and newer (`after`) [`McadSnapshot`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct McadDiff {
    pub before_sha256: String,
    pub after_sha256: String,
    pub board_diffs: Vec<McadBoardDiff>,
    pub harness_changed: bool,
    pub harness_added: Vec<String>,
    pub harness_removed: Vec<String>,
    pub harness_updated: Vec<String>,
    pub new_warnings: Vec<McadWarning>,
}

/// High-level change classification for a board occurrence in the assembly.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BoardChangeKind {
    Added,
    Removed,
    Modified,
}

/// Structural changes on a single board entry (`board_id`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct McadBoardDiff {
    pub board_id: String,
    pub kind: BoardChangeKind,
    pub transform_changed: bool,
    pub outline_or_holes_changed: bool,
    pub thickness_changed: bool,
    pub part_changes: Vec<McadPartChange>,
}

/// Change classification for a placed component or its 3D model references.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PartChangeKind {
    Added,
    Removed,
    MovedOrRotated,
    ModelChanged,
}

/// One component change within an [`McadBoardDiff`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct McadPartChange {
    pub designator: String,
    pub kind: PartChangeKind,
}

impl McadDiff {
    /// Compute the structural difference from `before` to `after`.
    pub fn between(before: &McadSnapshot, after: &McadSnapshot) -> Self {
        let before_boards: BTreeMap<&str, &McadBoardEntry> = before
            .boards
            .iter()
            .map(|b| (b.board_id.as_str(), b))
            .collect();
        let after_boards: BTreeMap<&str, &McadBoardEntry> = after
            .boards
            .iter()
            .map(|b| (b.board_id.as_str(), b))
            .collect();

        let mut board_diffs = Vec::new();

        for (&id, &b_after) in &after_boards {
            match before_boards.get(id) {
                None => {
                    let part_changes = b_after
                        .parts
                        .iter()
                        .map(|p| McadPartChange {
                            designator: p.designator.clone(),
                            kind: PartChangeKind::Added,
                        })
                        .collect();
                    board_diffs.push(McadBoardDiff {
                        board_id: id.to_string(),
                        kind: BoardChangeKind::Added,
                        transform_changed: true,
                        outline_or_holes_changed: true,
                        thickness_changed: true,
                        part_changes,
                    });
                }
                Some(&b_before) => {
                    if let Some(d) = diff_board(b_before, b_after) {
                        board_diffs.push(d);
                    }
                }
            }
        }

        for (&id, &b_before) in &before_boards {
            if !after_boards.contains_key(id) {
                let part_changes = b_before
                    .parts
                    .iter()
                    .map(|p| McadPartChange {
                        designator: p.designator.clone(),
                        kind: PartChangeKind::Removed,
                    })
                    .collect();
                board_diffs.push(McadBoardDiff {
                    board_id: id.to_string(),
                    kind: BoardChangeKind::Removed,
                    transform_changed: false,
                    outline_or_holes_changed: false,
                    thickness_changed: false,
                    part_changes,
                });
            }
        }

        let (harness_changed, harness_added, harness_removed, harness_updated) =
            diff_harness(&before.harness_3d, &after.harness_3d);

        let mut new_warnings = Vec::new();
        for w in after
            .warnings
            .iter()
            .chain(after.boards.iter().flat_map(|b| b.warnings.iter()))
        {
            let existed = before
                .warnings
                .iter()
                .chain(before.boards.iter().flat_map(|b| b.warnings.iter()))
                .any(|old| old == w);
            if !existed {
                new_warnings.push(w.clone());
            }
        }

        McadDiff {
            before_sha256: before.content_sha256.clone(),
            after_sha256: after.content_sha256.clone(),
            board_diffs,
            harness_changed,
            harness_added,
            harness_removed,
            harness_updated,
            new_warnings,
        }
    }

    /// True when neither boards nor 3D harness segments changed structurally.
    pub fn is_empty(&self) -> bool {
        self.board_diffs.is_empty() && !self.harness_changed
    }
}

fn diff_board(before: &McadBoardEntry, after: &McadBoardEntry) -> Option<McadBoardDiff> {
    let transform_changed = before.transform_4x4 != after.transform_4x4;
    let thickness_changed =
        (before.board_spec.thickness_mm - after.board_spec.thickness_mm).abs() > 1e-9;
    let outline_or_holes_changed = before.board_spec.outline != after.board_spec.outline
        || before.board_spec.cutouts != after.board_spec.cutouts
        || before.board_spec.holes != after.board_spec.holes
        || before.board_spec.slots != after.board_spec.slots;

    let before_parts: BTreeMap<&str, &McadPlacedPart> = before
        .parts
        .iter()
        .map(|p| (p.designator.as_str(), p))
        .collect();
    let after_parts: BTreeMap<&str, &McadPlacedPart> = after
        .parts
        .iter()
        .map(|p| (p.designator.as_str(), p))
        .collect();

    let mut part_changes = Vec::new();
    for (&des, &p_after) in &after_parts {
        match before_parts.get(des) {
            None => part_changes.push(McadPartChange {
                designator: des.to_string(),
                kind: PartChangeKind::Added,
            }),
            Some(&p_before) => {
                let pose_changed = p_before.side != p_after.side
                    || p_before.footprint != p_after.footprint
                    || (p_before.position_mm[0] - p_after.position_mm[0]).abs() > 1e-9
                    || (p_before.position_mm[1] - p_after.position_mm[1]).abs() > 1e-9
                    || (p_before.rotation_deg - p_after.rotation_deg).abs() > 1e-9;
                let models_changed = p_before.models != p_after.models;
                if models_changed && !pose_changed {
                    part_changes.push(McadPartChange {
                        designator: des.to_string(),
                        kind: PartChangeKind::ModelChanged,
                    });
                } else if pose_changed {
                    part_changes.push(McadPartChange {
                        designator: des.to_string(),
                        kind: PartChangeKind::MovedOrRotated,
                    });
                }
            }
        }
    }
    for &des in before_parts.keys() {
        if !after_parts.contains_key(des) {
            part_changes.push(McadPartChange {
                designator: des.to_string(),
                kind: PartChangeKind::Removed,
            });
        }
    }

    if !transform_changed
        && !outline_or_holes_changed
        && !thickness_changed
        && part_changes.is_empty()
    {
        None
    } else {
        Some(McadBoardDiff {
            board_id: after.board_id.clone(),
            kind: BoardChangeKind::Modified,
            transform_changed,
            outline_or_holes_changed,
            thickness_changed,
            part_changes,
        })
    }
}

fn diff_harness(
    before: &[HarnessSegment3d],
    after: &[HarnessSegment3d],
) -> (bool, Vec<String>, Vec<String>, Vec<String>) {
    let b_map: BTreeMap<&str, &HarnessSegment3d> =
        before.iter().map(|s| (s.segment_id.as_str(), s)).collect();
    let a_map: BTreeMap<&str, &HarnessSegment3d> =
        after.iter().map(|s| (s.segment_id.as_str(), s)).collect();

    let mut added = Vec::new();
    let mut removed = Vec::new();
    let mut updated = Vec::new();

    for (&id, &seg_a) in &a_map {
        match b_map.get(id) {
            None => added.push(id.to_string()),
            Some(&seg_b) if seg_b != seg_a => updated.push(id.to_string()),
            Some(_) => {}
        }
    }
    for &id in b_map.keys() {
        if !a_map.contains_key(id) {
            removed.push(id.to_string());
        }
    }
    let changed = !added.is_empty() || !removed.is_empty() || !updated.is_empty();
    (changed, added, removed, updated)
}
