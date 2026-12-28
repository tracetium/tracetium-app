//! Free objects that went to the other side of the board (Edit › Move › Flip Selection).

use super::Xf;
use std::collections::BTreeMap;
use tr_model::{
    Angle, Board, BoardBuilder, Coord, Hole, Layer, MaskSides, ObjKind, ObjectId, PadStack, Point,
    Shape,
};

/// What a flip changes in an object besides its place.
#[derive(Clone, PartialEq)]
enum Look {
    Track(Layer, Point),
    Arc(Layer, Coord, Angle, Angle),
    Fill(Layer, Point, Angle),
    Region(Layer, Shape),
    Text(Layer, Angle, bool),
    Pad(Angle, Box<PadStack>, Option<Hole>, MaskSides),
    Via((u8, u8), BTreeMap<u8, Coord>, (bool, bool)),
}

impl Look {
    /// The look without the tenting of a via.
    fn but_mask(&self) -> Look {
        let mut l = self.clone();
        if let Look::Via(_, _, tented) = &mut l {
            *tented = (false, false);
        }
        l
    }
}

/// The look and the place of a free object; `None` for a part of a component.
fn look(b: &Board, id: ObjectId) -> Option<(Look, Point)> {
    let i = id.0;
    match b.kind_of(id)? {
        ObjKind::Track => {
            let x = b.track(tr_model::TrackId(i))?;
            let look = Look::Track(x.layer, x.end - x.start);
            x.component.is_none().then_some((look, x.start))
        }
        ObjKind::Arc => {
            let x = b.arcs().get(tr_model::ArcId(i))?;
            let look = Look::Arc(x.layer, x.radius, x.start_angle, x.end_angle);
            x.component.is_none().then_some((look, x.center))
        }
        ObjKind::Fill => {
            let x = b.fills().get(tr_model::FillId(i))?;
            let look = Look::Fill(x.layer, x.corner2 - x.corner1, x.rotation);
            x.component.is_none().then_some((look, x.corner1))
        }
        ObjKind::Region => {
            let x = b.region(tr_model::RegionId(i))?;
            let at = x.shape.outer.vertices.first()?.p;
            let shape = Shape {
                outer: x.shape.outer.translated(-at),
                holes: x.shape.holes.iter().map(|h| h.translated(-at)).collect(),
            };
            let look = Look::Region(x.layer, shape);
            (x.component.is_none() && x.pad.is_none()).then_some((look, at))
        }
        ObjKind::Text => {
            let x = b.texts().get(tr_model::TextId(i))?;
            let look = Look::Text(x.layer, x.rotation, x.mirrored);
            x.component.is_none().then_some((look, x.position))
        }
        ObjKind::Pad => {
            let x = b.pad(tr_model::PadId(i))?;
            let look = Look::Pad(x.rotation, Box::new(x.stack.clone()), x.hole, x.read_sides);
            x.component.is_none().then_some((look, x.position))
        }
        ObjKind::Via => {
            let x = b.via(tr_model::ViaId(i))?;
            let tented = (x.tented_top, x.tented_bottom);
            let look = Look::Via((x.from, x.to), x.per_layer.clone(), tented);
            x.component.is_none().then_some((look, x.position))
        }
        _ => None,
    }
}

/// The free objects of `edited` that are flipped ones of `orig`, each with the change of its record (mirrored about its
/// old place, then shifted), and `orig` with them at their new places. `None` when nothing was flipped. Whatever else
/// was changed in such an object is a difference between that board and `edited`.
pub(super) fn flipped(orig: &Board, edited: &Board) -> Option<(Board, BTreeMap<ObjectId, Xf>)> {
    let mut ids: Vec<ObjectId> = Vec::new();
    ids.extend(edited.tracks().iter().map(|x| ObjectId::from(x.id)));
    ids.extend(edited.arcs().iter().map(|x| ObjectId::from(x.id)));
    ids.extend(edited.fills().iter().map(|x| ObjectId::from(x.id)));
    ids.extend(edited.regions().iter().map(|x| ObjectId::from(x.id)));
    ids.extend(edited.texts().iter().map(|x| ObjectId::from(x.id)));
    ids.extend(edited.pads().iter().map(|x| ObjectId::from(x.id)));
    ids.extend(edited.vias().iter().map(|x| ObjectId::from(x.id)));
    let changed = |id: &ObjectId| match (look(orig, *id), look(edited, *id)) {
        (Some((was, at)), Some((is, _))) if was != is => Some((*id, at)),
        _ => None,
    };
    let changed: Vec<(ObjectId, Point)> = ids.iter().filter_map(changed).collect();
    if changed.is_empty() {
        return None;
    }
    let mut mirrored = BoardBuilder::from_board(orig.clone());
    for (id, at) in &changed {
        mirrored.flip_object(*id, at.x);
    }
    let mut out = BTreeMap::new();
    let mut b = BoardBuilder::from_board(orig.clone());
    for (id, old) in changed {
        let (Some((was, from)), Some((is, to))) = (look(mirrored.board(), id), look(edited, id))
        else {
            continue;
        };
        // a via whose layers went over is a flipped one even when its mask was changed too (plan_masks writes that)
        let layers_went = look(orig, id).is_some_and(|(o, _)| o.but_mask() != is.but_mask());
        if was != is && !(layers_went && was.but_mask() == is.but_mask()) {
            continue;
        }
        let d = to - from;
        b.flip_object(id, old.x);
        b.translate(id, d);
        let mirror = Some(old.x);
        out.insert(
            id,
            Xf {
                mirror,
                ..Xf::shift(d)
            },
        );
    }
    (!out.is_empty()).then(|| (b.build(), out))
}
