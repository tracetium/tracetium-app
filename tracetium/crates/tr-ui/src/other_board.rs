//! Copy on one board, paste on another. A component is stored in a board file with the records of its footprint, and
//! another board does not have them: the file could not be saved. The records come from the file of the board the
//! component was copied from, as for a snippet ([`tr_io_refeda::board_footprint`]), and the copper layers are counted
//! on the other board's stack ([`fit_layers`]).
//!
//! Copying only keeps the board and the bytes of its file ([`ClipSource`]); the work is done at the first paste into
//! another board. What cannot be stored there is refused with the reason before anything is pasted.
use crate::snippets::file::fit_layers;
use std::sync::{Arc, OnceLock};
use tr_edit::{BoardClip, BoardEditor, ClipSource, PartRecords};
use tr_model::Board;

/// The components of `clip` for another board. `board` = the one they were copied from, read from the bytes `file`.
pub(crate) fn taken(
    clip: &BoardClip,
    board: &Board,
    file: &[u8],
) -> Result<Vec<PartRecords>, String> {
    let ids: Vec<_> = clip.components.iter().map(|c| c.comp.id).collect();
    let taken = tr_io_refeda::board_footprint::take_components(board, file, &ids)
        .map_err(|e| e.to_string())?;
    Ok(taken.into_iter().map(|t| (t.parts, t.records)).collect())
}

pub(crate) fn give(clip: &mut BoardClip, taken: Vec<PartRecords>) {
    for (c, (parts, records)) in clip.components.iter_mut().zip(taken) {
        (c.parts, c.records) = (parts, Some(records));
    }
}

fn is_kicad(doc: &str) -> bool {
    crate::kicad::kicad_ext(doc).is_some()
}

/// What a paste of `clip` puts on the board `to` of the document `doc`; the error says why it cannot.
pub(crate) fn clip_for(clip: &BoardClip, to: &BoardEditor, doc: &str) -> Result<BoardClip, String> {
    let mut out = clip.clone();
    let Some(from) = clip.origin.as_ref().filter(|o| o.editor != to.id()) else {
        return Ok(out);
    };
    // the writer of that format makes a footprint from the objects themselves
    if is_kicad(doc) {
        return Ok(out);
    }
    if !clip.components.is_empty() {
        let source = from.source.as_ref();
        let source = source.ok_or("the board it was copied from is closed, copy it again")?;
        let file = source.file.as_ref()?;
        let taken = source
            .taken
            .get_or_init(|| taken(clip, &source.board, file));
        give(&mut out, taken.clone()?);
    }
    fit_layers(&mut out, &from.stackup, to.board.stackup())?;
    Ok(out)
}

impl crate::TracetiumApp {
    /// Keep the board and the file of components just copied: both may be other ones when they are pasted.
    pub(crate) fn keep_clipboard_source(&mut self) {
        let clip = &mut self.board_clipboard;
        let Some(origin) = clip.origin.as_mut() else {
            return;
        };
        if clip.components.is_empty() || origin.source.is_some() {
            return;
        }
        let Some(p) = &self.project else {
            return;
        };
        let open = p.boards.iter().find_map(|(doc, lb)| {
            let lb = lb.as_ref().ok()?;
            (lb.ed.id() == origin.editor).then_some((doc, lb))
        });
        let Some((doc, lb)) = open else {
            return;
        };
        let file = if is_kicad(doc) {
            Err(format!(
                "{} comes from a .kicad_pcb board and cannot be stored in a .PcbDoc file",
                clip.components[0].comp.designator
            ))
        } else {
            p.template_bytes(doc)
        };
        origin.source = Some(Arc::new(ClipSource {
            board: lb.board().clone(),
            file,
            taken: OnceLock::new(),
        }));
    }
}
