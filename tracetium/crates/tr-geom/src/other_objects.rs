//! The geometry of a board made from the geometry of nearly the same board, for a check that needs both: the board as
//! it is and the board with its poured copper as regions.
use crate::board::GeomBoard;
use crate::model::{copper_ref, from_model_with_text, is_copper_obj, model_obj};
use tr_model::{Board, ObjectId};

/// [`from_model_with_text`] of `b`, made from `g` = the same of a board that differs from `b` only in whole copper objects:
/// it has `gone` more and lacks `new`. No other object may depend on them, as a pad does on the regions of its custom
/// shape. Objects, index and the order of every query are those of a geometry built from `b`; the texts of the two
/// boards are the same.
///
/// A board with plane layers (their copper depends on the objects) or without an outline is built from the start.
pub fn with_other_objects(
    mut g: GeomBoard,
    b: &Board,
    gone: impl Iterator<Item = ObjectId>,
    new: impl Iterator<Item = ObjectId>,
) -> GeomBoard {
    if crate::plane::plane_mask(b) != 0 || b.outline().is_empty() {
        return from_model_with_text(b, crate::plane::PlaneOpts::default(), g.text).0;
    }
    let n = b.copper_count();
    let new = new
        .filter_map(|id| copper_ref(b, id))
        .filter(is_copper_obj)
        .filter_map(|c| model_obj(b, c, n, 0))
        .collect();
    g.exchange(gone.map(|id| id.0), new);
    g
}
