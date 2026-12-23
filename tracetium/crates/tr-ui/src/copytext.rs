//! QUEUE Q-144 (parity P-pcb-0512): Edit › Copy As Text on a board – a plain-text description of the selected board
//! objects for the system clipboard, one line per object in selection order.
//!
//! The documented line shapes are `Component <Designator>-<Comment> (x,y) on <Layer>`, `Track (x1,y1)(x2,y2)
//! <Layer>` and `Via (x,y) <Start> to <Stop>`; the lines of the other kinds (pad, arc, fill, string, region,
//! polygon pour) follow the same pattern and are OUR wording. Coordinates are relative to the board origin, in the
//! board units (mm by default, mil after Q) with the unit written after each number (ASSUMPTION: the reference's
//! number format is not documented).
use tr_model::units::{to_mil, to_mm};
use tr_model::{Board, Coord, Layer, ObjKind, ObjectId, PadStack, Point, Side};

/// One line per object of `ids` that has a text form (nets, rules and other non-graphic ids are skipped), joined
/// with `\n`; empty when none has.
pub fn board_objects_text(board: &Board, ids: &[ObjectId], mil: bool) -> String {
    board_object_lines(board, ids, mil).join("\n")
}

/// The lines of [`board_objects_text`].
pub fn board_object_lines(board: &Board, ids: &[ObjectId], mil: bool) -> Vec<String> {
    let o = board.origin();
    let len = |v: Coord| {
        if mil {
            format!("{}mil", trim(to_mil(v), 3))
        } else {
            format!("{}mm", trim(to_mm(v), 4))
        }
    };
    let pt = |p: Point| format!("({},{})", len(p.x - o.x), len(p.y - o.y));
    let st = board.stackup();
    let lname = |l: Layer| st.layer_name(l);
    let n_cu = st.copper_count().max(1);
    let mut out = Vec::new();
    for id in ids {
        let line = match board.kind_of(*id) {
            Some(ObjKind::Component) => board.component(tr_model::ComponentId(id.0)).map(|c| {
                let layer = match c.side {
                    Side::Top => Layer::Copper(0),
                    Side::Bottom => Layer::Copper(n_cu - 1),
                };
                format!(
                    "Component {}-{} {} on {}",
                    c.designator,
                    c.comment,
                    pt(c.position),
                    lname(layer)
                )
            }),
            Some(ObjKind::Track) => board
                .track(tr_model::TrackId(id.0))
                .map(|t| format!("Track {}{} {}", pt(t.start), pt(t.end), lname(t.layer))),
            Some(ObjKind::Via) => board.via(tr_model::ViaId(id.0)).map(|v| {
                format!(
                    "Via {} {} to {}",
                    pt(v.position),
                    lname(Layer::Copper(v.from)),
                    lname(Layer::Copper(v.to))
                )
            }),
            Some(ObjKind::Pad) => board.pad(tr_model::PadId(id.0)).map(|p| {
                let owner = p
                    .component
                    .and_then(|c| board.component(c))
                    .map(|c| format!("{}-", c.designator))
                    .unwrap_or_default();
                let layer = match &p.stack {
                    PadStack::Smd { layer, .. } => lname(*layer),
                    PadStack::Through { .. } => "Multi-Layer".to_string(),
                };
                format!("Pad {owner}{} {} {layer}", p.name, pt(p.position))
            }),
            Some(ObjKind::Arc) => board.arc(tr_model::ArcId(id.0)).map(|a| {
                format!(
                    "Arc {} radius {} from {}° to {}° {}",
                    pt(a.center),
                    len(a.radius),
                    trim(a.start_angle, 3),
                    trim(a.end_angle, 3),
                    lname(a.layer)
                )
            }),
            Some(ObjKind::Fill) => board
                .fill(tr_model::FillId(id.0))
                .map(|f| format!("Fill {}{} {}", pt(f.corner1), pt(f.corner2), lname(f.layer))),
            Some(ObjKind::Text) => board.texts().get(tr_model::TextId(id.0)).map(|t| {
                format!(
                    "String \"{}\" {} {}",
                    t.text,
                    pt(t.position),
                    lname(t.layer)
                )
            }),
            Some(ObjKind::Region) => board.region(tr_model::RegionId(id.0)).map(|r| {
                let first = r
                    .shape
                    .outer
                    .vertices
                    .first()
                    .map(|v| pt(v.p))
                    .unwrap_or_default();
                format!(
                    "Region {} vertices from {first} {}",
                    r.shape.outer.vertices.len(),
                    lname(r.layer)
                )
            }),
            Some(ObjKind::Polygon) => board.polygon(tr_model::PolygonId(id.0)).map(|g| {
                let first = g
                    .outline
                    .vertices
                    .first()
                    .map(|v| pt(v.p))
                    .unwrap_or_default();
                format!(
                    "Polygon {} {} vertices from {first} {}",
                    g.name,
                    g.outline.vertices.len(),
                    lname(g.layer)
                )
            }),
            _ => None,
        };
        out.extend(line);
    }
    out
}

/// `v` with at most `dec` decimals, trailing zeros (and a trailing point) removed; "-0" becomes "0".
fn trim(v: f64, dec: usize) -> String {
    let s = format!("{v:.dec$}");
    let s = if s.contains('.') {
        s.trim_end_matches('0').trim_end_matches('.').to_string()
    } else {
        s
    };
    if s == "-0" {
        "0".into()
    } else {
        s
    }
}

#[cfg(test)]
mod tests {
    use super::trim;

    #[test]
    fn trim_drops_trailing_zeros() {
        assert_eq!(trim(12.7, 4), "12.7");
        assert_eq!(trim(10.0, 4), "10");
        assert_eq!(trim(-0.00001, 4), "0");
        assert_eq!(trim(0.12345, 4), "0.1235");
    }
}
