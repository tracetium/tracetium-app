//! Rule areas of a board file: a `(zone …)` list with a `(keepout (tracks not_allowed) …)` list forbids things
//! instead of holding copper. One list is one [`tr_model::Keepout`].

use crate::num::mm_to_coord;
use crate::pcb_read::arc_three;
use crate::sexpr::Node;
use tr_model::units::Point;
use tr_model::{ArcEdge, Contour, KeepoutRestrict, Shape, Vertex};

/// What the area forbids: `(tracks not_allowed)` … A word that is missing allows, as in the other program.
pub(crate) fn restrict(keepout: &Node, src: &str) -> KeepoutRestrict {
    let no = |name: &str| {
        keepout
            .child(src, name)
            .and_then(|c| c.arg(src, 0))
            .is_some_and(|v| v == "not_allowed")
    };
    KeepoutRestrict {
        tracks: no("tracks"),
        vias: no("vias"),
        pads: no("pads"),
        pours: no("copperpour"),
        components: no("footprints"),
    }
}

/// The area of a zone list on the board (not in a footprint): its first outline, every further one is a hole in it.
/// `None` when one of them cannot be read or encloses nothing.
pub(crate) fn area(zone: &Node, src: &str) -> Option<Shape> {
    let rings = zone.children(src, "polygon");
    let rings: Option<Vec<Contour>> = rings.map(|p| ring(p.child(src, "pts")?, src)).collect();
    let mut rings = rings?.into_iter();
    let mut s = Shape::new(rings.next()?);
    s.holes = rings.collect();
    Some(s)
}

/// `(pts (xy x y) … (arc (start …) (mid …) (end …)) …)` as a closed contour.
fn ring(pts: &Node, src: &str) -> Option<Contour> {
    let at = |n: &Node| {
        let c = |i| mm_to_coord(&n.arg(src, i)?);
        Some(Point::new(c(0)?, -c(1)?))
    };
    let mut v: Vec<Vertex> = Vec::new();
    for n in pts.items() {
        if n.is(src, "xy") {
            push(&mut v, Vertex::line(at(n)?));
        } else if n.is(src, "arc") {
            let p = |name| at(n.child(src, name)?);
            let (s, m, e) = (p("start")?, p("mid")?, p("end")?);
            let arc = arc_three(s, m, e).map(|(center, _, ccw)| ArcEdge { center, ccw });
            push(&mut v, Vertex { p: s, arc });
            push(&mut v, Vertex::line(e));
        }
    }
    if v.len() > 1 && v.last().map(|l| l.p) == v.first().map(|f| f.p) {
        v.pop();
    }
    let c = Contour { vertices: v };
    (c.signed_area2() != 0 || c.has_arcs()).then_some(c)
}

/// Add a vertex; one on the place of the last vertex takes its place (an arc starts where the edge before it ended).
fn push(v: &mut Vec<Vertex>, x: Vertex) {
    match v.last_mut() {
        Some(l) if l.p == x.p && l.arc.is_none() => *l = x,
        _ => v.push(x),
    }
}
