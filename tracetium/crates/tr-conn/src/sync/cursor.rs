//! Where the parts a change list adds are placed: in rows beside the board, one block per sheet.
use super::{file_unit, Placement};
use tr_model::{Board, Coord, Point};

pub(super) struct Cursor {
    x0: Coord,
    x: Coord,
    y: Coord,
    row_h: Coord,
    max_w: Coord,
    sheet: Option<String>,
}

impl Cursor {
    pub(super) fn new(board: &Board, pl: &Placement) -> Cursor {
        let bb = if tr_model::bounds::fits(board.outline()) {
            board.outline().bbox()
        } else {
            // a damaged outline: the parts go where they go on a board without one
            tr_model::Rect::EMPTY
        };
        let (x0, y, w) = if bb.is_empty() {
            (0, 0, tr_model::mm(100.0))
        } else {
            (
                bb.max.x + pl.gap,
                bb.max.y,
                (bb.max.x - bb.min.x).max(tr_model::mm(60.0)),
            )
        };
        Cursor {
            x0,
            x: x0,
            y,
            row_h: 0,
            max_w: w,
            sheet: None,
        }
    }
    /// Reference point for a footprint with box `bb` (relative to its reference point) of sheet `sheet`.
    pub(super) fn next(&mut self, bb: tr_model::Rect, sheet: &str, pl: &Placement) -> Point {
        let (w, h) = (bb.max.x - bb.min.x, bb.max.y - bb.min.y);
        let new_sheet = self.sheet.as_deref().is_some_and(|s| s != sheet);
        if new_sheet || (self.x > self.x0 && self.x + w > self.x0 + self.max_w) {
            self.y -= self.row_h + if new_sheet { pl.gap } else { pl.spacing };
            self.x = self.x0;
            self.row_h = 0;
        }
        self.sheet = Some(sheet.to_string());
        let snap = |v: Coord| {
            if pl.grid > 0 {
                (v as f64 / pl.grid as f64).round() as Coord * pl.grid
            } else {
                v
            }
        };
        // the box's top left corner goes to (x, y); a board file stores whole units of 1e-4 mil, so the grid point
        // is rounded to them (0.1 mm is not a whole number of those units)
        let p = Point::new(
            file_unit(snap(self.x - bb.min.x)),
            file_unit(snap(self.y - bb.max.y)),
        );
        self.x += w + pl.spacing;
        self.row_h = self.row_h.max(h);
        p
    }
}
