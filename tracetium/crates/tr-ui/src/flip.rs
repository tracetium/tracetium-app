//! The axis a component is flipped about. The reference tool mirrors a part that changes its layer in Properties about
//! the middle of its outline, and a part that is flipped while it is dragged about the cursor.

use tr_edit::BoardEditor;
use tr_model::units::{file_len, UNITS_PER_NM};
use tr_model::{
    Board, BoardBuilder, ComponentId, ComponentParts, Coord, Expansion, Font, Layer, ObjectId, Pad,
    PadStack, Point, Rect, Side, Text,
};
use tr_out::geom::Pt;

/// Properties › Layer: moves the component to the other side of the board, mirrored about the middle of its outline,
/// as one undo step. Returns whether a step was made.
pub fn flip_component(ed: &mut BoardEditor, id: ComponentId, label: &str) -> bool {
    let Some(axis) = middle_axis(&ed.board, id) else {
        return false;
    };
    ed.flip_about(&[id.into()], axis, label)
}

/// `L` while dragging: flips the dragged components about the vertical line through the cursor, on the snap grid.
pub fn flip_dragged(ed: &mut BoardEditor, cursor: Option<Point>) -> bool {
    let Some((ids, moved)) = ed.drag_state() else {
        return false;
    };
    let ids: Vec<ObjectId> = ids.to_vec();
    match cursor {
        Some(at) => {
            let at = tr_model::grid::snap_point(&ed.board.grids_or_default(), at, true);
            // the dragged objects are still at the place where the drag began
            ed.flip_about(&ids, at.x - moved.x, "Flip")
        }
        None => ed.flip_by(&ids, "Flip"),
    }
}

/// The vertical line through the middle of the component's outline. The outline is the box around everything the
/// component owns except its designator and comment, in the component's own directions. The line lies so that points on
/// the grid of the file stay on it.
pub fn middle_axis(board: &Board, id: ComponentId) -> Option<Coord> {
    let c = board.component(id)?;
    // the part turned back to 0 degrees, on a board of its own
    let mut scratch = BoardBuilder::new(board.copper_count(), 0);
    let mut parts = board.component_parts(id);
    for p in &mut parts.pads {
        // the rules stay behind on the board of the part
        (p.solder_mask, p.read_sides) = (Expansion::Manual(opening(board, p)), Default::default());
    }
    let copy = scratch.add_component_copy(c, &parts);
    scratch.rotate_component(copy, c.position, -c.rotation);
    let r = outline_box(scratch.board(), copy);
    if r.is_empty() {
        return Some(c.position.x);
    }
    let (sin, cos) = c.rotation.to_radians().sin_cos();
    let twice = |low: Coord, high: Coord, at: Coord| (low + high - 2 * at) as f64;
    let x = twice(r.min.x, r.max.x, c.position.x);
    let y = twice(r.min.y, r.max.y, c.position.y);
    // a mirrored point is this sum minus the point; both file grids are even, so half of it is a whole number
    let sum = file_len(2 * c.position.x + (x * cos - y * sin).round() as Coord);
    Some(sum / 2)
}

/// The box around the drawn objects of a component, without its designator and comment.
fn outline_box(b: &Board, id: ComponentId) -> Rect {
    let mut own = b.component_parts(id);
    own.texts.retain(|t| t.role == tr_model::TextRole::Free);
    drawn_box(b, &own)
}

/// How far the solder mask opening of a pad reaches beyond its land, on the side where it reaches further; a smaller
/// opening counts as none. Measured with values of a rule, of the pad and with no rule at all (4 mil); not measured with
/// a mask closed or different on one side, and for vias.
fn opening(b: &Board, p: &Pad) -> Coord {
    let sides = p.mask_sides();
    let outer = |s: Side| match s {
        Side::Top => Layer::Copper(0),
        Side::Bottom => Layer::Copper(b.copper_count().saturating_sub(1)),
    };
    let grow = |s: Side| match (&p.stack, sides.own_bottom) {
        (PadStack::Smd { layer, .. }, _) if *layer != outer(s) => None,
        _ if sides.tented == Some(s) => None,
        (_, Some((Expansion::Manual(v), _))) if s == Side::Bottom => Some(v),
        (_, Some(_)) if s == Side::Bottom => None,
        _ => b.mask_expansion_on(p, s),
    };
    grow(Side::Top).max(grow(Side::Bottom)).unwrap_or(0).max(0)
}

/// The box around drawn objects, the solder mask openings of the pads included; a hidden text does not count.
pub(crate) fn drawn_box(b: &Board, own: &ComponentParts) -> Rect {
    let n = b.copper_count();
    let mut r = Rect::EMPTY;
    for p in &own.pads {
        let land = tr_out::assembly::pad_bbox_exact(p, n, 0..n.max(1));
        r = r.union(land.inflate(opening(b, p)));
    }
    for v in &own.vias {
        r = r.union(v.bbox());
    }
    for t in &own.tracks {
        r = r.union(t.bbox());
    }
    for a in &own.arcs {
        r = r.union(arc_box(a));
    }
    for f in &own.fills {
        r = r.union(f.contour().bbox());
    }
    for x in &own.regions {
        r = r.union(x.shape.bbox());
    }
    for x in &own.bodies {
        r = r.union(x.outline.bbox());
    }
    for t in own.texts.iter().filter(|t| !t.hidden) {
        r = r.union(text_box(b, t));
    }
    r
}

/// The box around the drawn part of an arc.
fn arc_box(a: &tr_model::Arc) -> Rect {
    let sweep = (a.end_angle - a.start_angle).rem_euclid(360.0);
    if sweep == 0.0 {
        return a.bbox();
    }
    let mut r = Rect::new(a.start_point(), a.end_point());
    for quarter in [0.0, 90.0, 180.0, 270.0] {
        if (quarter - a.start_angle).rem_euclid(360.0) < sweep {
            r.include(a.point_at(quarter));
        }
    }
    r.inflate(a.width / 2)
}

/// The box around a text: the ink of a TrueType text, else the box of the stroke font.
fn text_box(b: &Board, t: &Text) -> Rect {
    let words = tr_out::font::resolve(b, t);
    let at = t.position;
    let nm = |v: Coord| v / UNITS_PER_NM;
    if let Font::TrueType { name, bold, italic } = &t.font {
        let found = tr_out::ttfont::find_face(name, *bold, *italic);
        let face = found
            .as_ref()
            .and_then(|(data, index)| tr_out::ttfont::TextFace::parse(data, *index));
        if let Some(face) = face {
            let anchor = Pt::new(nm(at.x), nm(at.y));
            let height = nm(t.height);
            let ink = tr_out::ttfont::text_contours(
                &face, &words, anchor, height, t.rotation, t.mirrored,
            );
            let mut r = Rect::EMPTY;
            for p in ink.iter().flatten() {
                r.include(Point::new(p.x * UNITS_PER_NM, p.y * UNITS_PER_NM));
            }
            return r;
        }
    }
    let (w, h) = tr_out::font::box_size(&words, nm(t.height), nm(t.stroke_width));
    let (w, h) = (w * UNITS_PER_NM, h * UNITS_PER_NM);
    let w = if t.mirrored { -w } else { w };
    let mut r = Rect::EMPTY;
    // further lines stand below the anchor
    let (low, high) = (t.height - h, t.height);
    for (x, y) in [(0, low), (w, low), (w, high), (0, high)] {
        r.include(Point::new(at.x + x, at.y + y).rotated(at, t.rotation));
    }
    r
}
