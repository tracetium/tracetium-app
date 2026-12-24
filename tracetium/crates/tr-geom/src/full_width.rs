//! Small separate pieces of a pour after Remove Necks: each ends up at least
//! the neck width `2h` wide or goes (Q-432, probe P1d's `Drop` answer).
//!
//! RefEDA keeps copper only from the full neck width up. The band of
//! [`drop_thin_pieces`](crate::pour::drop_thin_pieces) (it asks for a disk of
//! [`check_radius`](crate::neck::check_radius), up to 2 · tol smaller than
//! `h`) lets two kinds of narrower scraps through:
//!
//! * a piece the straight cuts left narrower than `2h`. No disk of radius `h`
//!   fits in the poured copper less the cuts – it goes;
//! * a piece about as big as the `2h` disk (a scrap of a thermal spoke at a
//!   via): the copper is wide enough, but the opening regrew it as an
//!   inscribed polygon up to 2 · tol narrower. It is regrown with fine arcs
//!   that contain the disk, inside the copper less the cuts, and goes if that
//!   would join it to other copper (the bridge would be narrower than `2h`).
//!   Two regrown pieces that meet both go: no order decides which one stays.
//!
//! Both questions are asked of copper with exact straight edges, so they need
//! no band.

use crate::boolean::{self, Join, Shapes, IP};
use crate::pour::{is_sliver, is_speck, rect_shapes, ring_box, NECK_SLACK, THIN_PIECE_SPAN};
use crate::shape::{BBox, Coord, Pt, UM};

/// Brings the small whole pieces of `kept` to the full width or drops them;
/// all other pieces are untouched. `kept` and `cuts` come from
/// [`remove_necks_cuts`](crate::pour::remove_necks_cuts) of `before`. Same
/// span and window limits as `drop_thin_pieces` (tiled == untiled).
pub fn full_width_pieces(
    kept: Shapes,
    before: &Shapes,
    cuts: &Shapes,
    h: Coord,
    tol: Coord,
    window: Option<BBox>,
) -> Shapes {
    if h <= 0 {
        return kept;
    }
    let boxes: Vec<BBox> = kept.iter().map(|p| piece_box(p)).collect();
    let fates: Vec<Fate> = kept
        .iter()
        .zip(&boxes)
        .map(|(piece, bb)| {
            if is_small_inside(bb, h, window) {
                fate(piece, bb, before, cuts, h, tol)
            } else {
                Fate::Stays
            }
        })
        .collect();
    // against the neighbours that stay and the regrown ones, so the order of the pieces is no matter
    let meets_other = |i: usize, full: &Shapes| {
        let near = boxes[i].inflate(h + 2 * UM);
        (0..kept.len()).any(|j| {
            j != i
                && boxes[j].inflate(h + 2 * UM).intersects(&near)
                && match &fates[j] {
                    Fate::Goes => false,
                    Fate::Regrown(other) => !boolean::intersection(full, other).is_empty(),
                    Fate::Stays => !boolean::intersection(full, &vec![kept[j].clone()]).is_empty(),
                }
        })
    };
    let mut out: Shapes = Vec::with_capacity(kept.len());
    for (i, piece) in kept.iter().enumerate() {
        match &fates[i] {
            Fate::Stays => out.push(piece.clone()),
            Fate::Regrown(full) if !meets_other(i, full) => {
                out.extend(full.iter().filter(|p| !is_speck(p)).cloned());
            }
            Fate::Regrown(_) | Fate::Goes => {}
        }
    }
    out
}

enum Fate {
    Stays,
    Regrown(Shapes),
    Goes,
}

fn fate(
    piece: &[Vec<IP>],
    bb: &BBox,
    before: &Shapes,
    cuts: &Shapes,
    h: Coord,
    tol: Coord,
) -> Fate {
    let he = (h - NECK_SLACK).max(1);
    let fine = tol.clamp(boolean::GRID, UM);
    let join = Join::Round(fine);
    let disk_centres = |x: &Shapes| {
        let mut c = boolean::offset(x, -he, join);
        c.retain(|c| !is_sliver(c));
        c
    };
    let one = vec![piece.to_vec()];
    if !disk_centres(&one).is_empty() {
        return Fate::Stays;
    }
    // a disk centred in the piece reaches at most `h` beyond it
    let near = bb.inflate(h + 2 * UM);
    let mut room = boolean::intersection(before, &rect_shapes(near));
    let cut: Shapes = cuts
        .iter()
        .filter(|c| piece_box(c).intersects(&near))
        .cloned()
        .collect();
    if !cut.is_empty() {
        room = boolean::difference(&room, &cut);
    }
    let centres = boolean::intersection(&disk_centres(&room), &one);
    if centres.is_empty() {
        return Fate::Goes;
    }
    // the chords of arcs of radius he + fine stay outside the disk of he
    let disks = boolean::intersection(&boolean::offset(&centres, he + fine, join), &room);
    Fate::Regrown(boolean::union(&one, &disks))
}

fn piece_box(piece: &[Vec<IP>]) -> BBox {
    piece
        .first()
        .map_or(BBox::around(Pt::new(0, 0), 0, 0), |o| ring_box(o))
}

/// Whether a piece with bbox `bb` is at most [`THIN_PIECE_SPAN`] · h across
/// and lies strictly inside `window` (touching it: a clip fragment of a
/// larger piece).
pub(crate) fn is_small_inside(bb: &BBox, h: Coord, window: Option<BBox>) -> bool {
    let (w, hh) = (bb.max.x - bb.min.x, bb.max.y - bb.min.y);
    w.max(hh) <= THIN_PIECE_SPAN * h
        && window.is_none_or(|win| {
            bb.min.x > win.min.x
                && bb.min.y > win.min.y
                && bb.max.x < win.max.x
                && bb.max.y < win.max.y
        })
}
