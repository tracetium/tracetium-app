//! Design › Board Shape › Move Board Shape (QUEUE Q-053 spec §4.7): the board outline with its cutouts floats on
//! the pointer by the lower-left corner of its box, is turned in quarter turns and mirrored, and is put down as ONE
//! undo step. Nothing else moves – the objects stay where they are (what is then outside the shape is reported).

use crate::pour_edit;
use crate::project::LoadedBoard;
use tr_model::units::Point;
use tr_model::{Board, Contour, ObjectId, PolygonId, Rect, RegionKind};

/// How the floating shape is turned: quarter turns counter-clockwise (0..=3) after an optional left-right mirror.
/// Space adds a turn, Shift+Space takes one; X mirrors left-right; Y mirrors top-bottom (= X and two turns).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Turn {
    pub quarters: u8,
    pub mirrored: bool,
}

impl Turn {
    pub fn ccw(self) -> Turn {
        Turn {
            quarters: (self.quarters + 1) % 4,
            ..self
        }
    }
    pub fn cw(self) -> Turn {
        Turn {
            quarters: (self.quarters + 3) % 4,
            ..self
        }
    }
    /// X: mirror the shape as it floats, left ↔ right.
    pub fn mirror_x(self) -> Turn {
        // mirror after the turns = mirror first, then the turns the other way round
        Turn {
            quarters: (4 - self.quarters) % 4,
            mirrored: !self.mirrored,
        }
    }
    /// Y: mirror the shape as it floats, top ↔ bottom.
    pub fn mirror_y(self) -> Turn {
        Turn {
            quarters: (6 - self.quarters) % 4,
            mirrored: !self.mirrored,
        }
    }
    fn apply(self, c: &Contour) -> Contour {
        let m = if self.mirrored {
            c.mirrored_x(0)
        } else {
            c.clone()
        };
        if self.quarters == 0 {
            m
        } else {
            m.rotated(Point::ORIGIN, 90.0 * self.quarters as f64)
        }
    }
    pub fn label(self) -> String {
        format!(
            "{}°{}",
            90 * self.quarters as u32,
            if self.mirrored { ", mirrored" } else { "" }
        )
    }
}

/// The floating shape: the outline and every board cutout (id of the cutout or of its region, outer contour and –
/// for a region – its holes), turned by `turn` and put with the lower-left corner of the OUTLINE's box on `at`.
pub struct Moved {
    pub outline: Contour,
    pub cutouts: Vec<(ObjectId, Contour, Vec<Contour>)>,
}

pub fn moved(board: &Board, turn: Turn, at: Point) -> Moved {
    let o = turn.apply(board.outline());
    let d = at - o.bbox().min;
    let put = |c: &Contour| turn.apply(c).translated(d);
    let mut cutouts: Vec<(ObjectId, Contour, Vec<Contour>)> = board
        .shape()
        .cutouts
        .iter()
        .map(|(id, c)| (ObjectId(id.0), put(c), Vec::new()))
        .collect();
    cutouts.extend(
        board
            .regions()
            .iter()
            .filter(|r| r.kind == RegionKind::BoardCutout)
            .map(|r| {
                (
                    ObjectId(r.id.0),
                    put(&r.shape.outer),
                    r.shape.holes.iter().map(put).collect(),
                )
            }),
    );
    Moved {
        outline: o.translated(d),
        cutouts,
    }
}

/// Put the board shape down (spec §4.7): outline and cutouts as [`moved`] gives them (file grid), ONE undo step
/// "Move Board Shape" that also pours every poured pour again (Repour Polygons After Modification on; else they are
/// listed as modified). `None` when the shape would be where it is. Returns the Messages line.
pub fn move_board_shape(
    lb: &mut LoadedBoard,
    turn: Turn,
    at: Point,
    auto_repour: bool,
) -> Option<String> {
    let m = moved(lb.board(), turn, at);
    let outline = crate::outline_edit::on_file_grid(&m.outline);
    if &outline == lb.board().outline() {
        return None;
    }
    let poured: Vec<PolygonId> = lb
        .board()
        .polygons()
        .iter()
        .filter(|p| !p.shelved && p.fill.is_some())
        .map(|p| p.id)
        .collect();
    let old_min = lb.board().outline().bbox().min;
    let cutouts = m.cutouts;
    let segments = cutouts
        .iter()
        .any(|(_, c, holes)| crate::region_segments::loses_arcs(c, holes));
    let poured2 = poured.clone();
    lb.ed.edit_with("Move Board Shape", move |b| {
        b.outline(outline);
        for (id, c, holes) in &cutouts {
            match b.board().kind_of(*id) {
                Some(tr_model::ObjKind::Region) => {
                    if let Some(r) = b.region_mut(tr_model::RegionId(id.0)) {
                        r.shape = crate::region_segments::region_shape(c, holes).0;
                    }
                }
                Some(tr_model::ObjKind::Cutout) => {
                    // a cutout kept with the board shape: taken out and put back where it is now
                    b.remove(*id);
                    b.add_cutout(crate::outline_edit::on_file_grid(c));
                }
                _ => {}
            }
        }
        if auto_repour {
            let set = pour_edit::repour_set(b.board(), &poured2, Rect::EMPTY);
            pour_edit::repour_in(b, &set);
        }
    });
    if !auto_repour {
        lb.modified_pours.extend(poured);
    }
    pour_edit::note_cutouts(lb);
    let new_min = lb.board().outline().bbox().min;
    let d = new_min - old_min;
    let mut msg = format!(
        "Move Board Shape: moved by ({:.3}, {:.3}) mm, turned {}",
        tr_model::units::to_mm(d.x),
        tr_model::units::to_mm(d.y),
        turn.label()
    );
    if let Some(out) = pour_edit::outside_message(lb.board()) {
        msg.push_str(". ");
        msg.push_str(&out);
    }
    if segments {
        msg.push_str(". ");
        msg.push_str(&crate::region_segments::note("Board cutout"));
    }
    Some(msg)
}

impl crate::TracetiumApp {
    /// Design › Board Shape › Move Board Shape: the outline floats on the pointer until a click or Enter puts it
    /// down; refused on a rigid-flex board like the other board shape commands.
    pub fn move_board_shape_tool(&mut self, ctx: &egui::Context, doc: &str) {
        if let Some(why) = self.board_shape_refused(doc) {
            self.messages.push(format!("Move Board Shape: {why}"));
            return;
        }
        ctx.data_mut(|d| d.remove::<bool>(egui::Id::new(("bshape_edit", doc))));
        if let Some(p) = self.project.as_mut() {
            p.board_selection.remove(doc);
        }
        self.tool = Some(crate::Tool::BoardMoveShape(Turn::default()));
    }

    /// The click / Enter of Move Board Shape.
    pub fn move_board_shape_here(&mut self, doc: &str, turn: Turn, at: Point) {
        let auto = !self.board_defaults.no_auto_repour;
        let Some(Some(Ok(lb))) = self.project.as_mut().map(|p| p.boards.get_mut(doc)) else {
            return;
        };
        let m = move_board_shape(lb, turn, at, auto).unwrap_or_else(|| {
            "Move Board Shape: the shape is where it was – nothing changed".to_string()
        });
        self.messages.push(m);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tr_model::units::mm;

    /// An L-shaped outline, so every turn and mirror gives another shape.
    fn l_shape() -> Contour {
        Contour::from_points([
            Point::mm(0.0, 0.0),
            Point::mm(30.0, 0.0),
            Point::mm(30.0, 10.0),
            Point::mm(10.0, 10.0),
            Point::mm(10.0, 20.0),
            Point::mm(0.0, 20.0),
        ])
    }

    #[test]
    fn turns_and_mirrors_compose_like_the_keys() {
        let c = l_shape();
        let t0 = Turn::default();
        // four quarter turns are a full turn; cw undoes ccw
        assert_eq!(t0.ccw().ccw().ccw().ccw(), t0);
        assert_eq!(t0.ccw().cw(), t0);
        // a quarter turn swaps the box
        let q = t0.ccw().apply(&c).bbox();
        assert_eq!((q.width(), q.height()), (mm(20.0), mm(30.0)));
        // X twice / Y twice are nothing; X then Y is a half turn
        for t in [t0, t0.ccw(), t0.ccw().ccw(), t0.cw()] {
            assert_eq!(t.mirror_x().mirror_x(), t);
            assert_eq!(t.mirror_y().mirror_y(), t);
            assert_eq!(t.mirror_x().mirror_y(), t.ccw().ccw());
        }
        // X mirrors the shape AS IT FLOATS left ↔ right: the turned shape, then mirrored
        let turned = t0.ccw().apply(&c);
        let want = turned.mirrored_x(0);
        let got = t0.ccw().mirror_x().apply(&c);
        let norm = |c: &Contour| {
            let bb = c.bbox();
            let mut v: Vec<Point> = c.vertices.iter().map(|v| v.p - bb.min).collect();
            v.sort_by_key(|p| (p.x, p.y));
            v
        };
        assert_eq!(norm(&got), norm(&want));
        // Y mirrors top ↔ bottom: same box, the notch moves from the top to the bottom
        let y = t0.mirror_y().apply(&c);
        let (yb, cb) = (y.bbox(), c.bbox());
        assert_eq!((yb.width(), yb.height()), (cb.width(), cb.height()));
        assert!(norm(&y).contains(&Point::new(mm(10.0), mm(10.0))));
        let ny = norm(&y);
        assert!(
            ny.contains(&Point::new(mm(30.0), mm(20.0)))
                && ny.contains(&Point::new(mm(10.0), 0))
                && !ny.contains(&Point::new(mm(30.0), 0)),
            "{ny:?}"
        );
        // areas keep their size
        assert_eq!(y.signed_area2().abs(), c.signed_area2().abs());
        assert_eq!(got.signed_area2().abs(), c.signed_area2().abs());
    }
}
