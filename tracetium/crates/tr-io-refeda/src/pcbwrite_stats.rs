//! What a save did to a board file, and whether the file reads back with other object ids than the board in memory.
//!
//! Object ids follow the order of the file. An editor that keeps its board after a save that moved them would compare
//! the wrong objects at the next save – refused then as "record differs after writing" for a board nobody touched.
//!
//! Licence: MIT OR Apache-2.0.

use tr_model::{Board, ObjKind, ObjectId, RuleId};

/// What the writer did.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PcbWriteStats {
    /// Records patched.
    pub patched: usize,
    /// Streams rebuilt (all others copied unchanged).
    pub streams: Vec<String>,
    /// Records added (tracks, vias) – since writer v1.
    pub added: usize,
    /// Records dropped (tracks, vias) – since writer v1.
    pub deleted: usize,
    /// An object reads back under another id than the written board has it, whatever the counts say.
    pub renumbered: bool,
    /// What the user has to know, one sentence each: damaged parts of the file that were kept as they are, what the
    /// save repaired, texts aligned anew.
    pub notes: Vec<String>,
}

impl PcbWriteStats {
    /// [`PcbWriteStats::notes`] as the end of a "Saved …" message.
    pub fn notes_text(&self) -> String {
        self.notes.iter().map(|n| format!(" – {n}")).collect()
    }

    /// The file got new / fewer records: object ids of a re-read differ from the editor's (reload after saving).
    pub fn structural(&self) -> bool {
        self.renumbered || self.added + self.deleted > 0
    }
}

/// The object `id` of `b`, without the extra view rules: they are not records of the file.
fn stored(b: &Board, id: u64) -> Option<ObjKind> {
    let kind = b.kind_of(ObjectId(id))?;
    let view_only =
        kind == ObjKind::Rule && b.rules().get(RuleId(id)).is_some_and(|r| r.is_derived());
    (!view_only).then_some(kind)
}

/// `back` (the written file, already known to hold the same objects in the same order per kind) has an object under
/// another id than `edited`.
pub(crate) fn renumbered(back: &Board, edited: &Board) -> bool {
    (0..back.next_id().max(edited.next_id())).any(|id| stored(back, id) != stored(edited, id))
}
