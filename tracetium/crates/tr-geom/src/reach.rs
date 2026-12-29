//! Pours and planes on a board that reaches out of the range of the polygon engine ([`crate::boolean`], about 1.07 m
//! from the origin): a board far from the origin, or one far object of a damaged file. Such a pour is left alone and
//! named; an object out of range that lies nowhere near a pour does not hinder it.
use crate::boolean::{place_of, Place};
use crate::land_connect::{pad_gap, via_gap};
use crate::model::{pour_opts, ModelClearance};
use crate::shape::BBox;
use std::borrow::Cow;
use std::collections::BTreeMap;
use tr_model::units::{to_mm, Coord, Point, Rect};
use tr_model::{Board, BoardBuilder, Contour, KeepoutGeom, Layer, ObjectId, PolygonId};

/// Is the box within the range of the polygon engine (an empty one is)?
pub fn in_reach(r: Rect) -> bool {
    r.is_empty() || place_of([BBox::from(r)]) == Place::InRange
}

/// Are all `contours` within the range of the polygon engine?
pub fn contours_in_reach<'a>(contours: impl IntoIterator<Item = &'a Contour>) -> bool {
    contours.into_iter().all(|c| in_reach(c.bbox()))
}

/// Does the board shape keep pour `p` from being computed: does it leave the range of the polygon engine and limit it?
pub fn shape_hinders(b: &Board, p: &tr_model::Polygon) -> bool {
    !in_reach(b.outline().bbox()) && crate::pour_edge::outline_limits(b, p)
}

/// How far the polygon engine reaches, for a sentence to the user.
pub const REACH_TEXT: &str = "1.07 m from the origin";

/// Why a pour cannot be computed.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum LeftWhy {
    Outline,
    BoardShape,
    /// An object in or near the pour reaches out of the range: what it is and the middle of its box.
    Object(&'static str, Point),
}

impl std::fmt::Display for LeftWhy {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            LeftWhy::Outline => write!(f, "its outline reaches farther than {REACH_TEXT}"),
            LeftWhy::BoardShape => write!(f, "the board shape reaches farther than {REACH_TEXT}"),
            LeftWhy::Object(what, at) => write!(
                f,
                "a {what} in or beside it, its middle at ({:.3}, {:.3}) mm, reaches farther than {REACH_TEXT}",
                to_mm(at.x),
                to_mm(at.y)
            ),
        }
    }
}

/// An object that leaves the range.
pub(crate) struct Far {
    pub(crate) id: ObjectId,
    what: &'static str,
    /// The copper layer it lies on, `None`: it can matter on every one.
    layer: Option<Layer>,
    /// The pour whose copper it is: poured again, it goes.
    pour: Option<PolygonId>,
    bbox: Rect,
    /// The gap it keeps from copper by a setting of its own, which the rules do not know.
    gap: Coord,
}

pub(crate) fn far_objects(b: &Board) -> Vec<Far> {
    let mut out = Vec::new();
    let mut add = |id: ObjectId, what, layer: Option<Layer>, bbox: Rect| {
        if !in_reach(bbox) {
            let layer = layer.filter(|l| !matches!(l, Layer::KeepOut | Layer::MultiLayer));
            out.push(Far {
                id,
                what,
                layer,
                pour: None,
                bbox,
                gap: 0,
            });
        }
    };
    let line = |a: Point, b: Point, width: Coord| Rect::new(a, b).inflate((width / 2).max(0));
    for p in b.pads().iter() {
        add(p.id.into(), "pad", None, p.bbox());
    }
    for t in b.tracks().iter() {
        let bbox = line(t.start, t.end, t.width);
        add(t.id.into(), "track", Some(t.layer), bbox);
    }
    for a in b.arcs().iter() {
        add(a.id.into(), "arc", Some(a.layer), a.drawn_bbox());
    }
    for v in b.vias().iter() {
        add(v.id.into(), "via", None, v.bbox());
    }
    for x in b.fills().iter() {
        add(x.id.into(), "fill", Some(x.layer), x.contour().bbox());
    }
    for r in b.regions().iter() {
        let layer = (r.kind != tr_model::RegionKind::BoardCutout).then_some(r.layer);
        add(r.id.into(), "region", layer, r.shape.bbox_with_holes());
    }
    for (id, c) in b.board_cutouts() {
        if b.region(tr_model::RegionId(id.0)).is_none() {
            add(id, "board cutout", None, c.bbox());
        }
    }
    for k in b.keepouts().iter() {
        let bbox = match &k.geom {
            KeepoutGeom::Track { start, end, width } => line(*start, *end, *width),
            KeepoutGeom::Arc {
                center,
                radius,
                start_angle,
                end_angle,
                width,
            } => tr_model::pcb::arc_bbox(*center, *radius, (*start_angle, *end_angle), *width),
            KeepoutGeom::Area(s) => s.bbox_with_holes(),
        };
        add(k.id.into(), "keep-out", None, bbox);
    }
    for p in b.polygons().iter() {
        let copper = p.fill.iter().flatten();
        let bbox = copper.fold(Rect::EMPTY, |r, s| r.union(s.bbox_with_holes()));
        add(p.id.into(), "polygon pour", Some(p.layer), bbox);
    }
    for f in &mut out {
        let own = |t: &tr_model::Track| t.pour;
        f.pour = b.track(tr_model::TrackId(f.id.0)).and_then(own);
        // the shape of a custom pad connects as its pad
        let region = b.region(tr_model::RegionId(f.id.0));
        let pad = region.map_or(Some(tr_model::PadId(f.id.0)), |r| r.pad);
        let pad = pad.and_then(|p| b.pad(p)).map(pad_gap);
        f.gap = pad
            .or_else(|| b.via(tr_model::ViaId(f.id.0)).map(via_gap))
            .unwrap_or(0);
    }
    out
}

/// The pours of a board that the polygon engine can compute.
pub struct Pourable<'a> {
    /// The board without the objects out of range that touch no pour but those of `left`: what [`crate::pour`] takes.
    /// For computing only: never write it to a file.
    pub board: Cow<'a, Board>,
    /// The pours (the shelved ones too) that cannot be computed, and why.
    pub left: BTreeMap<PolygonId, LeftWhy>,
}

/// Sort the pours of `b` into those the polygon engine can compute and those it cannot.
pub fn pourable(b: &Board) -> Pourable<'_> {
    let far = far_objects(b);
    let shape = in_reach(b.outline().bbox());
    let outside = |p: &tr_model::Polygon| !in_reach(p.outline.bbox());
    if far.is_empty() && shape && !b.polygons().iter().any(outside) {
        return Pourable {
            board: Cow::Borrowed(b),
            left: BTreeMap::new(),
        };
    }
    let rule = ModelClearance::new(b);
    let mut left = BTreeMap::new();
    for p in b.polygons().iter() {
        let why = if outside(p) {
            Some(LeftWhy::Outline)
        } else if shape_hinders(b, p) {
            Some(LeftWhy::BoardShape)
        } else {
            // more than the pour looks at: twice its own reach
            let reach = crate::pour::pour_reach(&rule, &pour_opts(b, p));
            let near = p.outline.bbox().inflate(reach.saturating_mul(2));
            let hit = |f: &&Far| {
                f.id != ObjectId::from(p.id)
                    && f.pour != Some(p.id)
                    && f.layer.is_none_or(|l| l == p.layer)
                    && f.bbox.inflate(f.gap.saturating_mul(2)).intersects(&near)
            };
            far.iter().find(hit).map(|f| {
                let mid = |a: Coord, b: Coord| a / 2 + b / 2;
                let at = Point::new(
                    mid(f.bbox.min.x, f.bbox.max.x),
                    mid(f.bbox.min.y, f.bbox.max.y),
                );
                LeftWhy::Object(f.what, at)
            })
        };
        if let Some(why) = why {
            left.insert(p.id, why);
        }
    }
    Pourable {
        board: Cow::Owned(without(b, &far)),
        left,
    }
}

/// Do the board shape and every object of `b` lie within the range of the polygon engine?
pub fn board_in_reach(b: &Board) -> bool {
    in_reach(b.outline().bbox()) && far_objects(b).is_empty()
}

/// `b` without the objects `far`; a pour among them stays, without its copper.
pub(crate) fn without(b: &Board, far: &[Far]) -> Board {
    let mut e = BoardBuilder::from_board(b.clone());
    for f in far {
        match e.polygon_mut(PolygonId(f.id.0)) {
            Some(p) => p.fill = None,
            None => {
                e.remove(f.id);
            }
        }
    }
    e.build()
}

/// The board as plane layers can be computed on it, and what is left out of it (`None`: nothing). Without a board
/// shape in range there is no plane copper.
pub fn plane_board(b: &Board) -> (Cow<'_, Board>, Option<String>) {
    let far = far_objects(b);
    let shape = in_reach(b.outline().bbox());
    if (far.is_empty() && shape) || crate::plane::plane_mask(b) == 0 {
        return (Cow::Borrowed(b), None);
    }
    let mut near = without(b, &far);
    let what = if shape {
        let n = far.len();
        format!(
            "{n} object(s) that reach farther than {REACH_TEXT} are left out of the connections"
        )
    } else {
        let mut stack = near.stackup().clone();
        for e in &mut stack.entries {
            if let tr_model::StackEntry::Copper { kind, .. } = e {
                *kind = tr_model::CopperKind::Signal;
            }
        }
        let mut e = BoardBuilder::from_board(near);
        e.stackup(stack);
        near = e.build();
        format!("the board shape reaches farther than {REACH_TEXT}: the copper of the plane layers is not computed, their nets look open")
    };
    (Cow::Owned(near), Some(what))
}
