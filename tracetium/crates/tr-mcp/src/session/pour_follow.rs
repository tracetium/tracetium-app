//! Moved polygon pours are poured again inside the Move step, as after a drop in the window; the answer of the tool
//! says so – in its own module (code_guidelines G23).

use super::*;

/// The pours that followed an edit: those poured again in its step, or – with automatic repour switched off – those
/// waiting for Repour Modified.
#[derive(Default)]
pub(super) struct Followed {
    repoured: Vec<Value>,
    waiting: Vec<u64>,
}

/// Move the board objects `ids` by `d` (one undo step "Move").
pub(super) fn move_on_board(
    lb: &mut tr_ui::project::LoadedBoard,
    auto: bool,
    ids: &[tr_model::ObjectId],
    d: Point,
) -> Followed {
    let changed = tr_ui::pour_edit::move_objects(lb, auto, ids, d);
    let b = lb.board();
    let moves_pour = ids
        .iter()
        .any(|i| b.kind_of(*i) == Some(tr_model::ObjKind::Polygon));
    Followed {
        repoured: changed
            .iter()
            .filter_map(|id| b.polygon(*id))
            .map(|g| polygon_json(b, g))
            .collect(),
        waiting: if moves_pour && !auto {
            lb.modified_pours.iter().map(|i| i.0).collect()
        } else {
            Vec::new()
        },
    }
}

impl Followed {
    /// Add `repoured` / `modified_pours` and a sentence about them to the answer.
    pub(super) fn add_to(self, r: &mut ToolOk) {
        let Some(m) = r.data.as_object_mut() else {
            return;
        };
        if !self.repoured.is_empty() {
            r.text.push_str(&format!(
                " – {} polygon pour(s) poured again at the old and new place, in the same undo step",
                self.repoured.len()
            ));
            merge_repoured(m, self.repoured);
        }
        if !self.waiting.is_empty() {
            r.text.push_str(
                " – automatic repour is switched off: the moved pours wait for repour (which: modified)",
            );
            m.insert("modified_pours".into(), json!(self.waiting));
        }
    }
}

/// Add pours to `repoured` of an answer; a pour already listed there gets its newer state.
pub(super) fn merge_repoured(m: &mut Map<String, Value>, new: Vec<Value>) {
    let list = m.entry("repoured").or_insert_with(|| json!([]));
    if let Some(list) = list.as_array_mut() {
        list.retain(|g| !new.iter().any(|n| n["id"] == g["id"]));
        list.extend(new);
    }
}
