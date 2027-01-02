//! Board hit testing + selection overlay (R3). Clicking a component's copper / body selects the component (RefEDA
//! behaviour); free vias, tracks, arcs and pads are picked by their copper.
use crate::view::View;
use crate::viewcfg::ObjClass;
use egui::{Color32, Painter, Stroke};
use tr_model::units::dist2;
use tr_model::{Board, Coord, Layer, ObjKind, ObjectId, Point, Rect};

/// Area a component occupies: its pads, owned tracks / arcs / fills and body outlines.
pub fn component_box(board: &Board, c: tr_model::ComponentId) -> Rect {
    let mut r = Rect::EMPTY;
    for p in board.pads().iter().filter(|p| p.component == Some(c)) {
        r = r.union(p.bbox());
    }
    for t in board.tracks().iter().filter(|t| t.component == Some(c)) {
        r = r.union(t.bbox());
    }
    for a in board.arcs().iter().filter(|a| a.component == Some(c)) {
        r = r.union(a.bbox());
    }
    for v in board.vias().iter().filter(|v| v.component == Some(c)) {
        r = r.union(v.bbox());
    }
    for b in board.bodies().iter().filter(|b| b.component == Some(c)) {
        r = r.union(b.outline.bbox());
    }
    if r.is_empty() {
        if let Some(c) = board.component(c) {
            r.include(c.position);
            r = r.inflate(tr_model::mil(10.0));
        }
    }
    r
}

/// [`component_box`] of every component, in the order of the board, in one pass over its objects: a pick asks for all
/// of them, and box by box that is components × objects (Q-397: the pick list picks once per object under the click).
pub(crate) fn component_boxes(board: &Board) -> Vec<(tr_model::ComponentId, Rect)> {
    let mut out: Vec<_> = (board.components().iter())
        .map(|c| (c.id, Rect::EMPTY))
        .collect();
    let at: std::collections::HashMap<_, _> = out
        .iter()
        .enumerate()
        .map(|(k, (id, _))| (*id, k))
        .collect();
    let mut join = |c: Option<tr_model::ComponentId>, bbox: &dyn Fn() -> Rect| {
        if let Some(k) = c.and_then(|c| at.get(&c)) {
            out[*k].1 = out[*k].1.union(bbox());
        }
    };
    for p in board.pads().iter() {
        join(p.component, &|| p.bbox());
    }
    for t in board.tracks().iter() {
        join(t.component, &|| t.bbox());
    }
    for a in board.arcs().iter() {
        join(a.component, &|| a.bbox());
    }
    for v in board.vias().iter() {
        join(v.component, &|| v.bbox());
    }
    for b in board.bodies().iter() {
        join(b.component, &|| b.outline.bbox());
    }
    for (c, r) in &mut out {
        if r.is_empty() {
            *r = component_box(board, *c);
        }
    }
    out
}

/// Bounding box of a pickable object.
pub fn object_box(board: &Board, id: ObjectId) -> Rect {
    match board.kind_of(id) {
        Some(ObjKind::Component) => component_box(board, tr_model::ComponentId(id.0)),
        Some(ObjKind::Track) => board
            .track(tr_model::TrackId(id.0))
            .map(|t| t.bbox())
            .unwrap_or(Rect::EMPTY),
        Some(ObjKind::Arc) => board
            .arc(tr_model::ArcId(id.0))
            .map(|t| t.bbox())
            .unwrap_or(Rect::EMPTY),
        Some(ObjKind::Via) => board
            .via(tr_model::ViaId(id.0))
            .map(|t| t.bbox())
            .unwrap_or(Rect::EMPTY),
        Some(ObjKind::Pad) => board
            .pad(tr_model::PadId(id.0))
            .map(|t| t.bbox())
            .unwrap_or(Rect::EMPTY),
        // UX baseline gaps 8b / 8c: free fills, strings and regions get a selection frame and a drag ghost too
        Some(ObjKind::Fill) => board
            .fills()
            .get(tr_model::FillId(id.0))
            .map(fill_box)
            .unwrap_or(Rect::EMPTY),
        Some(ObjKind::Text) => board
            .texts()
            .get(tr_model::TextId(id.0))
            .map(|t| string_box(t, &crate::board::shown_text(board, t)))
            .unwrap_or(Rect::EMPTY),
        Some(ObjKind::Region) => board
            .regions()
            .get(tr_model::RegionId(id.0))
            .map(region_box)
            .unwrap_or(Rect::EMPTY),
        // Q-473: a free 3D body is framed by its outline
        Some(ObjKind::Body) => board
            .bodies()
            .get(tr_model::BodyId(id.0))
            .map(|b| b.outline.bbox())
            .unwrap_or(Rect::EMPTY),
        _ => Rect::EMPTY,
    }
}

/// The box of everything drawn of `board`: its outline, or without one (a library footprint) all objects on all layers,
/// not only the copper as [`Board::bbox`] has it.
pub fn drawn_box(board: &Board) -> Rect {
    if !board.shape().outline.is_empty() {
        return board.bbox();
    }
    let texts = board.texts().iter().filter(|t| !t.hidden);
    (board.tracks().iter().map(|t| t.bbox()))
        .chain(board.arcs().iter().map(|a| a.bbox()))
        .chain(board.fills().iter().map(fill_box))
        .chain(board.regions().iter().map(region_box))
        .chain(board.bodies().iter().map(|b| b.outline.bbox()))
        .chain(texts.map(text_box))
        .fold(board.bbox(), |all, b| all.union(b))
}

fn bbox_of(points: impl IntoIterator<Item = Point>) -> Rect {
    let (mut lo, mut hi) = (
        Point::new(Coord::MAX, Coord::MAX),
        Point::new(Coord::MIN, Coord::MIN),
    );
    let mut any = false;
    for q in points {
        any = true;
        lo = Point::new(lo.x.min(q.x), lo.y.min(q.y));
        hi = Point::new(hi.x.max(q.x), hi.y.max(q.y));
    }
    if any {
        Rect::new(lo, hi)
    } else {
        Rect::EMPTY
    }
}

/// Does `p` lie in the fill, or within `tol` of it (the point turned back by the fill's rotation about its centre)?
fn in_fill(f: &tr_model::Fill, p: Point, tol: Coord) -> bool {
    let r = Rect::new(f.corner1, f.corner2);
    let c = r.center();
    let (s, co) = (-f.rotation).to_radians().sin_cos();
    let (dx, dy) = ((p.x - c.x) as f64, (p.y - c.y) as f64);
    let q = Point::new(
        c.x + (dx * co - dy * s) as i64,
        c.y + (dx * s + dy * co) as i64,
    );
    r.inflate(tol).contains(q)
}

/// Bounding box of a fill: its two corners turned by the fill's rotation about its centre (as drawn and picked).
pub fn fill_box(f: &tr_model::Fill) -> Rect {
    let r = Rect::new(f.corner1, f.corner2);
    if f.rotation == 0.0 {
        return r;
    }
    let c = r.center();
    let (s, co) = f.rotation.to_radians().sin_cos();
    let turn = |x: Coord, y: Coord| {
        let (dx, dy) = ((x - c.x) as f64, (y - c.y) as f64);
        Point::new(
            c.x + (dx * co - dy * s).round() as Coord,
            c.y + (dx * s + dy * co).round() as Coord,
        )
    };
    bbox_of([
        turn(r.min.x, r.min.y),
        turn(r.max.x, r.min.y),
        turn(r.max.x, r.max.y),
        turn(r.min.x, r.max.y),
    ])
}

/// Bounding box of a free text: the box [`pick_board`] picks (anchor bottom-left, to the left when mirrored, about
/// 0.75 × height per character) turned by the rotation about the anchor.
pub fn text_box(t: &tr_model::Text) -> Rect {
    string_box(t, &t.text)
}

/// Width of the string `shown` at the height of `t`: about 0.75 × height per character.
fn string_width(t: &tr_model::Text, shown: &str) -> i64 {
    (shown.chars().count().max(1) as f64 * t.height as f64 * 0.75) as i64
}

/// [`text_box`] of the string the board shows for `t` (".Designator" of a component shows its designator).
fn string_box(t: &tr_model::Text, shown: &str) -> Rect {
    let w = string_width(t, shown);
    let w = if t.mirrored { -w } else { w };
    let (s, co) = t.rotation.to_radians().sin_cos();
    let at = |x: i64, y: i64| {
        let (x, y) = (x as f64, y as f64);
        Point::new(
            t.position.x + (x * co - y * s).round() as Coord,
            t.position.y + (x * s + y * co).round() as Coord,
        )
    };
    bbox_of([at(0, 0), at(w, 0), at(w, t.height), at(0, t.height)])
}

/// Bounding box of a region's outer ring (arcs flattened to 0.5 mil).
pub fn region_box(r: &tr_model::Region) -> Rect {
    bbox_of(r.shape.outer.flatten(tr_model::units::mil(0.5)))
}

/// A free region (no component, no pad shape): solid copper, polygon pour cutout or board cutout (Q-053).
fn free_region(r: &tr_model::Region) -> bool {
    r.component.is_none() && r.pad.is_none()
}

pub(crate) fn seg_dist2(p: Point, a: Point, b: Point) -> f64 {
    let (ax, ay, bx, by, px, py) = (
        a.x as f64, a.y as f64, b.x as f64, b.y as f64, p.x as f64, p.y as f64,
    );
    let (dx, dy) = (bx - ax, by - ay);
    let l2 = dx * dx + dy * dy;
    let t = if l2 == 0.0 {
        0.0
    } else {
        (((px - ax) * dx + (py - ay) * dy) / l2).clamp(0.0, 1.0)
    };
    let (qx, qy) = (ax + t * dx, ay + t * dy);
    (px - qx).powi(2) + (py - qy).powi(2)
}

/// Even-odd point-in-polygon test on a closed ring.
fn in_ring(p: Point, ring: &[Point]) -> bool {
    let mut inside = false;
    let n = ring.len();
    for i in 0..n {
        let (a, b) = (ring[i], ring[(i + n - 1) % n]);
        if (a.y > p.y) != (b.y > p.y) {
            let x = a.x as f64 + (p.y - a.y) as f64 * (b.x - a.x) as f64 / (b.y - a.y) as f64;
            if (p.x as f64) < x {
                inside = !inside;
            }
        }
    }
    inside
}

/// Is `p` on the box of the string `t` shows ([`string_box`] before it is turned)?
fn text_hit(board: &Board, t: &tr_model::Text, p: Point, tol: Coord) -> bool {
    let w = string_width(t, &crate::board::shown_text(board, t));
    let (s, co) = (-t.rotation).to_radians().sin_cos();
    let (dx, dy) = ((p.x - t.position.x) as f64, (p.y - t.position.y) as f64);
    let (lx, ly) = ((dx * co - dy * s) as i64, (dx * s + dy * co) as i64);
    let lx = if t.mirrored { -lx } else { lx };
    lx >= -tol && lx <= w + tol && ly >= -tol && ly <= t.height + tol
}

/// The designator or comment string of a component, as the board shows it.
fn own_string(t: &tr_model::Text) -> bool {
    t.component.is_some() && t.role != tr_model::TextRole::Free && !t.hidden
}

/// Free copper at `p` that `allow` accepts is drawn over a string on `layer`: over one on the bottom overlay, under one
/// on the top overlay. (The active layer, which the view draws last, is not known here.)
fn under_copper(
    board: &Board,
    p: Point,
    layer: Layer,
    visible: &dyn Fn(Layer) -> bool,
    allow: &dyn Fn(ObjectId) -> bool,
) -> bool {
    let order = crate::board::draw_order(board);
    let rank = |l: Layer| order.iter().position(|x| *x == l);
    let over = |l: Layer| rank(l) > rank(layer);
    let shown = crate::viewcfg::shown;
    let n = board.copper_count();
    let via = |v: &tr_model::Via| {
        let r = i128::from(v.diameter / 2);
        (0..n).any(|i| v.spans(i) && visible(Layer::Copper(i))) && dist2(p, v.position) <= r * r
    };
    let track = |t: &tr_model::Track| {
        let r = (t.width / 2) as f64;
        visible(t.layer) && over(t.layer) && seg_dist2(p, t.start, t.end) <= r * r
    };
    let arc = |a: &tr_model::Arc| {
        let off = (dist2(p, a.center) as f64).sqrt() - a.radius as f64;
        let on = off.abs() <= (a.width / 2) as f64 && a.bbox().contains(p);
        visible(a.layer) && over(a.layer) && on
    };
    let pad = |x: &tr_model::Pad| {
        let l = match x.stack {
            tr_model::PadStack::Smd { layer, .. } => layer,
            _ => Layer::MultiLayer,
        };
        over(l) && x.bbox().contains(p)
    };
    let vias = || {
        let mut free = board.vias().iter().filter(|v| v.component.is_none());
        over(Layer::MultiLayer) && free.any(|v| via(v) && allow(v.id.into()))
    };
    let tracks = || {
        let free = |t: &&tr_model::Track| t.component.is_none() && t.pour.is_none();
        let mut free = board.tracks().iter().filter(free);
        free.any(|t| track(t) && allow(t.id.into()))
    };
    let arcs = || {
        let mut free = board.arcs().iter().filter(|a| a.component.is_none());
        free.any(|a| arc(a) && allow(a.id.into()))
    };
    let pads = || {
        let mut free = board.pads().iter().filter(|x| x.component.is_none());
        free.any(|x| pad(x) && allow(x.id.into()))
    };
    (shown(ObjClass::Vias) && vias())
        || (shown(ObjClass::Tracks) && tracks())
        || (shown(ObjClass::Arcs) && arcs())
        || (shown(ObjClass::Pads) && pads())
}

/// The string `p` lies on, for a pick before the copper: a string drawn over the copper it crosses is what the pointer
/// is on; one below it ([`under_copper`]) waits for its turn. Only the string itself, without the pick tolerance:
/// beside it the copper is taken. The strings of a component stay behind a component they lie on.
fn string_on_top(
    board: &Board,
    p: Point,
    tol: Coord,
    visible: &dyn Fn(Layer) -> bool,
    allow: &dyn Fn(ObjectId) -> bool,
) -> Option<ObjectId> {
    if !crate::viewcfg::shown(ObjClass::Texts) {
        return None;
    }
    let mut on_component = None;
    let mut behind = || {
        *on_component.get_or_insert_with(|| {
            component_boxes(board)
                .into_iter()
                .any(|(c, r)| r.inflate(tol).contains(p) && allow(c.into()))
        })
    };
    board
        .texts()
        .iter()
        .filter(|t| (t.component.is_none() && !t.hidden) || own_string(t))
        .filter(|t| visible(t.layer) && text_hit(board, t, p, 0) && allow(t.id.into()))
        // a component without a comment has an empty string: there is nothing to see over the copper
        .filter(|t| !crate::board::shown_text(board, t).trim().is_empty())
        .filter(|t| !under_copper(board, p, t.layer, visible, allow))
        .find(|t| t.component.is_none() || !behind())
        .map(|t| t.id.into())
}

/// What a press at `p` takes hold of: a selected string, track, arc, via or pad under the pointer, whatever lies over
/// it, else what a click takes ([`pick_board_where`]). So the object chosen from the list of overlapping objects is the
/// one that is dragged. A selected part or area does not count: what lies on it can still be dragged on its own.
pub fn grab_board_where(
    board: &Board,
    p: Point,
    tol: Coord,
    visible: &dyn Fn(Layer) -> bool,
    allow: &dyn Fn(ObjectId) -> bool,
    selected: &[ObjectId],
) -> Option<ObjectId> {
    let held = |id: ObjectId| {
        use ObjKind::{Arc, Pad, Text, Track, Via};
        selected.contains(&id)
            && matches!(board.kind_of(id), Some(Text | Track | Arc | Via | Pad))
            && allow(id)
    };
    pick_board_where(board, p, 0, visible, &held)
        .or_else(|| pick_board_where(board, p, tol, visible, allow))
}

/// The object under `p` (a string `p` lies on > free via > free track / arc > free pad > free text near `p` > free
/// fill > component > edge of a free 3D body > free region, smallest component first, a component above its own
/// designator / comment string) on visible layers.
pub fn pick_board(
    board: &Board,
    p: Point,
    tol: Coord,
    visible: &dyn Fn(Layer) -> bool,
) -> Option<ObjectId> {
    pick_board_where(board, p, tol, visible, &|_| true)
}

/// [`pick_board`] limited to objects `allow` accepts (Selection Filter, UX baseline gap 16): an object that is not
/// allowed is skipped and the next candidate under `p` wins (a track filtered out over a part picks the part).
pub fn pick_board_where(
    board: &Board,
    p: Point,
    tol: Coord,
    visible: &dyn Fn(Layer) -> bool,
    allow: &dyn Fn(ObjectId) -> bool,
) -> Option<ObjectId> {
    let n = board.copper_count();
    // Q-146: an object kind View Configuration hides (or makes fully transparent) cannot be picked
    let style = crate::viewcfg::current();
    let on = |k: ObjClass| style.shown(k);
    if let Some(id) = string_on_top(board, p, tol, visible, allow) {
        return Some(id);
    }
    // a via of a footprint is picked as its component (below), like the component's pads
    for v in board
        .vias()
        .iter()
        .filter(|v| v.component.is_none() && on(ObjClass::Vias))
    {
        let r = v.diameter / 2 + tol;
        if (0..n).any(|i| v.spans(i) && visible(Layer::Copper(i)))
            && dist2(p, v.position) <= (r as i128) * (r as i128)
            && allow(v.id.into())
        {
            return Some(v.id.into());
        }
    }
    // Q-121 part 3: a lattice track of a file pour (`Track::pour`) is picked as its pour, like a part's track as the part
    // Q-142: of the tracks within reach the one nearest to the cursor (by distance to its edge), not the first of the
    // list – a click on a short track next to the end of a longer one takes the short track
    let mut best: Option<(f64, ObjectId)> = None;
    for t in board.tracks().iter().filter(|t| {
        t.component.is_none() && t.pour.is_none() && visible(t.layer) && on(ObjClass::Tracks)
    }) {
        let half = (t.width / 2) as f64;
        let r = half + tol as f64;
        let d2 = seg_dist2(p, t.start, t.end);
        if d2 <= r * r && allow(t.id.into()) {
            let edge = (d2.sqrt() - half).max(0.0);
            if best.is_none_or(|(e, _)| edge < e) {
                best = Some((edge, t.id.into()));
            }
        }
    }
    if let Some((_, id)) = best {
        return Some(id);
    }
    for a in board
        .arcs()
        .iter()
        .filter(|a| a.component.is_none() && visible(a.layer) && on(ObjClass::Arcs))
    {
        let d = (dist2(p, a.center) as f64).sqrt();
        if (d - a.radius as f64).abs() <= (a.width / 2 + tol) as f64
            && a.bbox().inflate(tol).contains(p)
            && allow(a.id.into())
        {
            return Some(a.id.into());
        }
    }
    for pd in board
        .pads()
        .iter()
        .filter(|x| x.component.is_none() && on(ObjClass::Pads))
    {
        if pd.bbox().inflate(tol).contains(p) && allow(pd.id.into()) {
            return Some(pd.id.into());
        }
    }
    // free texts (UX baseline gap 8): the text box from the anchor (bottom-left; to the left when mirrored), about
    // 0.75 × height per character, turned by the rotation
    for t in board
        .texts()
        .iter()
        .filter(|t| t.component.is_none() && !t.hidden && visible(t.layer) && on(ObjClass::Texts))
    {
        if text_hit(board, t, p, tol) && allow(t.id.into()) {
            return Some(t.id.into());
        }
    }
    // free fills (UX baseline gap 8)
    for f in board.fills().iter().filter(|f| {
        f.component.is_none() && !f.flags.polygon_fill && visible(f.layer) && on(ObjClass::Fills)
    }) {
        if in_fill(f, p, tol) && allow(f.id.into()) {
            return Some(f.id.into());
        }
    }
    let comp: Option<ObjectId> = component_boxes(board)
        .into_iter()
        .filter(|(c, r)| r.inflate(tol).contains(p) && allow((*c).into()))
        .min_by_key(|(_, r)| (r.width() as i128) * (r.height() as i128))
        .map(|(c, _)| c.into());
    if comp.is_some() {
        return comp;
    }
    // the designator / comment string of a component beside its body: picked on its own, so it can be moved. Over a
    // component the component is taken; the list of overlapping objects and the Selection Filter still reach the string
    for t in (board.texts().iter().filter(|t| own_string(t)))
        .filter(|t| visible(t.layer) && on(ObjClass::Texts) && text_hit(board, t, p, tol))
    {
        if allow(t.id.into()) {
            return Some(t.id.into());
        }
    }
    // the edge of a free 3D body (Q-473; a body of a part is picked as its part above); its area is taken like a pour's
    if let Some(id) = body_edges_at(board, p, tol, visible)
        .into_iter()
        .find(|id| allow(*id))
    {
        return Some(id);
    }
    // free regions (UX baseline gap 8, Place › Solid Region; cutouts since Q-053) – lowest priority, smallest first:
    // inside the outer ring and in no hole, or within `tol` of the outer ring
    board
        .regions()
        .iter()
        .filter(|r| free_region(r) && visible(r.layer) && on(region_class(r)) && allow(r.id.into()))
        .filter_map(|r| {
            let outer = r.shape.outer.flatten(tr_model::units::mil(0.5));
            let (mut lo, mut hi) = (
                Point::new(Coord::MAX, Coord::MAX),
                Point::new(Coord::MIN, Coord::MIN),
            );
            for q in &outer {
                lo = Point::new(lo.x.min(q.x), lo.y.min(q.y));
                hi = Point::new(hi.x.max(q.x), hi.y.max(q.y));
            }
            let bb = Rect::new(lo, hi);
            if outer.len() < 3 || !bb.inflate(tol).contains(p) {
                return None;
            }
            let near = (0..outer.len()).any(|i| {
                seg_dist2(p, outer[i], outer[(i + 1) % outer.len()]) <= (tol as f64).powi(2)
            });
            let inside = in_ring(p, &outer)
                && !r
                    .shape
                    .holes
                    .iter()
                    .any(|h| in_ring(p, &h.flatten(tr_model::units::mil(0.5))));
            (near || inside).then(|| (r.id, (bb.width() as i128) * (bb.height() as i128)))
        })
        .min_by_key(|(_, a)| *a)
        .map(|(id, _)| id.into())
}

/// Polygon pour whose outline contains `p` on a visible layer (smallest outline first) – selection of a polygon by
/// clicking its area (R3 Tools › Polygon Pours › Repour Selected); not used for dragging.
pub fn polygon_at(
    board: &Board,
    p: Point,
    visible: &dyn Fn(Layer) -> bool,
) -> Option<tr_model::PolygonId> {
    polygons_at(board, p, visible).into_iter().next()
}

/// Every polygon pour whose outline contains `p` on a visible layer, smallest outline first (QUEUE Q-097: the
/// overlap chooser lists them all; [`polygon_at`] takes the first).
pub fn polygons_at(
    board: &Board,
    p: Point,
    visible: &dyn Fn(Layer) -> bool,
) -> Vec<tr_model::PolygonId> {
    pours_at(board, p, visible)
        .into_iter()
        .map(|x| x.0)
        .collect()
}

/// [`polygons_at`] with the sizes of their boxes.
fn pours_at(
    board: &Board,
    p: Point,
    visible: &dyn Fn(Layer) -> bool,
) -> Vec<(tr_model::PolygonId, i128)> {
    let inside = |pts: &[Point]| {
        let mut c = false;
        let n = pts.len();
        for i in 0..n {
            let (a, b) = (pts[i], pts[(i + n - 1) % n]);
            if (a.y > p.y) != (b.y > p.y) {
                let x = a.x as f64 + (p.y - a.y) as f64 * (b.x - a.x) as f64 / (b.y - a.y) as f64;
                if (p.x as f64) < x {
                    c = !c;
                }
            }
        }
        c
    };
    let mut found = board
        .polygons()
        .iter()
        .filter(|g| visible(g.layer) && crate::viewcfg::shown(ObjClass::Polygons))
        .filter_map(|g| {
            let pts = g.outline.flatten(tr_model::units::mm(0.05));
            (pts.len() >= 3 && inside(&pts)).then(|| {
                let mut bb = tr_model::Rect::EMPTY;
                for q in &pts {
                    bb.include(*q);
                }
                (g.id, (bb.width() as i128) * (bb.height() as i128))
            })
        })
        .collect::<Vec<_>>();
    found.sort_by_key(|x| x.1);
    found
}

/// The free 3D bodies on visible layers that `hit` accepts by their outline ring, with the size of their boxes.
fn free_bodies(
    board: &Board,
    p: Point,
    tol: Coord,
    visible: &dyn Fn(Layer) -> bool,
    hit: &dyn Fn(&[Point]) -> bool,
) -> Vec<(i128, ObjectId)> {
    if !crate::viewcfg::shown(ObjClass::Bodies) {
        return Vec::new();
    }
    let mut found: Vec<(i128, ObjectId)> = board
        .bodies()
        .iter()
        .filter(|b| b.component.is_none() && visible(b.layer))
        .filter_map(|b| {
            let ring = b.outline.flatten(tr_model::units::mil(0.5));
            let bb = bbox_of(ring.iter().copied());
            (ring.len() >= 3 && bb.inflate(tol).contains(p) && hit(&ring))
                .then(|| ((bb.width() as i128) * (bb.height() as i128), b.id.into()))
        })
        .collect();
    found.sort_by_key(|x| x.0);
    found
}

/// The free 3D bodies whose outline runs within `tol` of `p`, smallest first.
pub fn body_edges_at(
    board: &Board,
    p: Point,
    tol: Coord,
    visible: &dyn Fn(Layer) -> bool,
) -> Vec<ObjectId> {
    let r2 = (tol as f64).powi(2);
    let near = |ring: &[Point]| {
        (0..ring.len()).any(|i| seg_dist2(p, ring[i], ring[(i + 1) % ring.len()]) <= r2)
    };
    let found = free_bodies(board, p, tol, visible, &near);
    found.into_iter().map(|x| x.1).collect()
}

fn bodies_around(
    board: &Board,
    p: Point,
    visible: &dyn Fn(Layer) -> bool,
) -> Vec<(i128, ObjectId)> {
    free_bodies(board, p, 0, visible, &|ring| in_ring(p, ring))
}

/// The areas `p` lies in, smallest first: polygon pours and free 3D bodies (Q-473). An enclosure covers the whole board
/// as a pour does, so both are taken only where nothing else is under the pointer.
pub fn areas_at(board: &Board, p: Point, visible: &dyn Fn(Layer) -> bool) -> Vec<ObjectId> {
    let mut all = bodies_around(board, p, visible);
    all.extend(
        pours_at(board, p, visible)
            .into_iter()
            .map(|(g, a)| (a, g.into())),
    );
    all.sort_by_key(|x| x.0);
    all.into_iter().map(|x| x.1).collect()
}

/// Every object under `p` that `allow` accepts, in the order a plain click takes them ([`pick_board_where`] first,
/// then the next one with the earlier ones left out) – the overlap chooser of QUEUE Q-097. Areas are not
/// included (see [`areas_at`]).
pub fn pick_all_board_where(
    board: &Board,
    p: Point,
    tol: Coord,
    visible: &dyn Fn(Layer) -> bool,
    allow: &dyn Fn(ObjectId) -> bool,
) -> Vec<ObjectId> {
    let mut out: Vec<ObjectId> = Vec::new();
    while out.len() < 64 {
        let seen = out.clone();
        match pick_board_where(board, p, tol, visible, &|id| {
            allow(id) && !seen.contains(&id)
        }) {
            Some(id) => out.push(id),
            None => break,
        }
    }
    out
}

/// How far `p` is outside the pad's box (0 inside), then how far from its centre – the order in which pads within
/// the pick tolerance are preferred: the pad under the cursor wins over a neighbour that is merely close.
fn pad_rank(pd: &tr_model::Pad, p: Point) -> (i128, i128) {
    let r = pd.bbox();
    let dx = (r.min.x - p.x).max(p.x - r.max.x).max(0) as i128;
    let dy = (r.min.y - p.y).max(p.y - r.max.y).max(0) as i128;
    (dx * dx + dy * dy, dist2(p, pd.position))
}

/// The pads a pick at `p` with tolerance `tol` may mean on `layer` (SMD pads of other layers ignored; through-hole
/// pads on every layer), the one under / nearest to `p` first.
fn pads_at(
    board: &Board,
    p: Point,
    tol: Coord,
    layer: Option<Layer>,
) -> impl Iterator<Item = &tr_model::Pad> {
    let mut hit: Vec<&tr_model::Pad> = board
        .pads()
        .iter()
        .filter(|pd| {
            (match &pd.stack {
                tr_model::PadStack::Smd { layer: l, .. } => layer.is_none_or(|x| x == *l),
                tr_model::PadStack::Through { .. } => true,
            }) && pd.bbox().inflate(tol).contains(p)
        })
        .collect();
    hit.sort_by_key(|pd| pad_rank(pd, p));
    hit.into_iter()
}

/// Pad under `p` on `layer` (SMD pads of other layers ignored; through-hole pads on every layer) – a track starts at
/// its centre (RefEDA snaps to the pad's hot spot). Of several pads within `tol` the one under the cursor is taken,
/// else the nearest (two pads of a small part lie within one tolerance of each other when the view is zoomed out).
pub fn pad_at(board: &Board, p: Point, tol: Coord, layer: Option<Layer>) -> Option<&tr_model::Pad> {
    pads_at(board, p, tol, layer).next()
}

/// Net of the copper under `p` on `layer` (or a multi-layer object) – pads (also a component's), vias, tracks, arcs –
/// for the start of an interactive track / a new via (R3). `None` = no copper or no net.
pub fn net_at(
    board: &Board,
    p: Point,
    tol: Coord,
    layer: Option<Layer>,
) -> Option<tr_model::NetId> {
    let on = |l: Layer| layer.is_none_or(|x| x == l);
    if let Some(pd) = pads_at(board, p, tol, layer).find(|pd| pd.net.is_some()) {
        return pd.net;
    }
    for v in board.vias().iter() {
        let r = v.diameter / 2 + tol;
        if v.net.is_some() && dist2(p, v.position) <= (r as i128) * (r as i128) {
            return v.net;
        }
    }
    for t in board
        .tracks()
        .iter()
        .filter(|t| t.net.is_some() && on(t.layer))
    {
        let r = (t.width / 2 + tol) as f64;
        if seg_dist2(p, t.start, t.end) <= r * r {
            return t.net;
        }
    }
    for a in board
        .arcs()
        .iter()
        .filter(|a| a.net.is_some() && on(a.layer))
    {
        let d = (dist2(p, a.center) as f64).sqrt();
        if (d - a.radius as f64).abs() <= (a.width / 2 + tol) as f64
            && a.bbox().inflate(tol).contains(p)
        {
            return a.net;
        }
    }
    None
}

/// Net of a new through via at `p`: that of [`net_at`] exactly at `p` on any layer, else the net of the poured copper,
/// fill or copper region there – on the layer `current` first, then on the others, when that copper is all on one
/// net – and where there is no such copper that of [`net_at`] within `tol`.
pub fn via_net(
    board: &Board,
    p: Point,
    tol: Coord,
    current: Option<Layer>,
) -> Option<tr_model::NetId> {
    if let Some(n) = net_at(board, p, 0, None) {
        return Some(n);
    }
    let within = |s: &tr_model::Shape| {
        let ring = |c: &tr_model::Contour| in_ring(p, &c.flatten(tr_model::units::mil(0.5)));
        s.outer.bbox().contains(p) && ring(&s.outer) && !s.holes.iter().any(ring)
    };
    let pours = board.polygons().iter().filter_map(|q| {
        if q.shelved || q.flags.keepout {
            return None;
        }
        let poured = q.fill.as_ref()?.iter().any(within);
        poured.then_some((q.layer, q.net?))
    });
    let regions = (board.regions().iter())
        .filter(|r| r.kind == tr_model::RegionKind::Copper && !r.flags.keepout)
        .filter(|r| within(&r.shape))
        .filter_map(|r| Some((r.layer, r.net?)));
    let fills = (board.fills().iter())
        .filter(|f| !f.flags.keepout && in_fill(f, p, 0))
        .filter_map(|f| Some((f.layer, f.net?)));
    let nets: Vec<_> = (pours.chain(regions).chain(fills))
        .filter(|(l, _)| matches!(l, Layer::Copper(_)))
        .collect();
    if nets.is_empty() {
        return net_at(board, p, tol, None);
    }
    let here: Vec<_> = nets
        .iter()
        .filter(|(l, _)| Some(*l) == current)
        .copied()
        .collect();
    let from = if here.is_empty() { &nets } else { &here };
    let n = from.first()?.1;
    from.iter().all(|(_, m)| *m == n).then_some(n)
}

/// Selection overlay; `delta` shifts the boxes (ghost of a drag in progress).
pub fn paint_board_selection(
    painter: &Painter,
    view: &View,
    board: &Board,
    ids: &[ObjectId],
    delta: Point,
) {
    for id in ids {
        let r = object_box(board, *id);
        if r.is_empty() {
            continue;
        }
        let a = view.to_screen(r.min + delta);
        let b = view.to_screen(r.max + delta);
        painter.rect_stroke(
            egui::Rect::from_two_pos(a, b).expand(2.0),
            0.0,
            Stroke::new(1.5, selection_color()),
            egui::StrokeKind::Outside,
        );
    }
}

/// Colour of the selection boxes: View Configuration › System Colours › Selections (Q-146), else white.
pub fn selection_color() -> Color32 {
    crate::viewcfg::system_or(
        crate::viewcfg::SysColor::Selection,
        Color32::from_rgb(255, 255, 255),
    )
}

/// Object kind of a region in View Configuration › Object Visibility (Q-146).
pub fn region_class(r: &tr_model::Region) -> ObjClass {
    match r.kind {
        tr_model::RegionKind::Copper | tr_model::RegionKind::BoardCutout => ObjClass::Regions,
        tr_model::RegionKind::PolygonCutout
        | tr_model::RegionKind::Cavity
        | tr_model::RegionKind::Named => ObjClass::Cutouts,
    }
}

/// Segment `a`–`b` crosses or lies in `r` (Liang–Barsky clip).
fn seg_touches(a: Point, b: Point, r: &Rect) -> bool {
    if r.contains(a) || r.contains(b) {
        return true;
    }
    let (x0, y0) = (a.x as f64, a.y as f64);
    let (dx, dy) = ((b.x - a.x) as f64, (b.y - a.y) as f64);
    let (mut t0, mut t1) = (0.0f64, 1.0f64);
    for (p, q) in [
        (-dx, x0 - r.min.x as f64),
        (dx, r.max.x as f64 - x0),
        (-dy, y0 - r.min.y as f64),
        (dy, r.max.y as f64 - y0),
    ] {
        if p == 0.0 {
            if q < 0.0 {
                return false;
            }
        } else {
            let t = q / p;
            if p < 0.0 {
                t0 = t0.max(t);
            } else {
                t1 = t1.min(t);
            }
            if t0 > t1 {
                return false;
            }
        }
    }
    true
}

/// Area selection on a board (owner click-test #4 item 1): components, free vias, tracks, arcs, pads, fills, strings
/// and copper regions on visible layers that lie fully inside `area` (`touching` = false, left→right drag) or touch it (`touching` = true,
/// right→left). Tracks count on their centre line when touching; a component on its pads + body box.
pub fn in_area(
    board: &Board,
    area: Rect,
    touching: bool,
    visible: &dyn Fn(Layer) -> bool,
) -> Vec<ObjectId> {
    let inside = |r: &Rect| {
        !r.is_empty()
            && r.min.x >= area.min.x
            && r.min.y >= area.min.y
            && r.max.x <= area.max.x
            && r.max.y <= area.max.y
    };
    let take = |r: &Rect| {
        if touching {
            r.intersects(&area)
        } else {
            inside(r)
        }
    };
    let mut out: Vec<ObjectId> = Vec::new();
    let n = board.copper_count();
    let style = crate::viewcfg::current();
    let on = |k: ObjClass| style.shown(k);
    for v in board
        .vias()
        .iter()
        .filter(|v| v.component.is_none() && on(ObjClass::Vias))
    {
        if (0..n).any(|i| v.spans(i) && visible(Layer::Copper(i))) && take(&v.bbox()) {
            out.push(v.id.into());
        }
    }
    // Q-121 part 3: a lattice track of a file pour (`Track::pour`) is picked as its pour, like a part's track as the part
    for t in board.tracks().iter().filter(|t| {
        t.component.is_none() && t.pour.is_none() && visible(t.layer) && on(ObjClass::Tracks)
    }) {
        let hit = if touching {
            seg_touches(t.start, t.end, &area)
        } else {
            inside(&t.bbox())
        };
        if hit {
            out.push(t.id.into());
        }
    }
    for a in board
        .arcs()
        .iter()
        .filter(|a| a.component.is_none() && visible(a.layer) && on(ObjClass::Arcs))
    {
        if take(&a.bbox()) {
            out.push(a.id.into());
        }
    }
    for pd in board
        .pads()
        .iter()
        .filter(|x| x.component.is_none() && on(ObjClass::Pads))
    {
        if take(&pd.bbox()) {
            out.push(pd.id.into());
        }
    }
    // UX baseline gaps 8b / 8c: free fills, free strings and free copper regions (box inside / touching)
    for f in board.fills().iter().filter(|f| {
        f.component.is_none() && !f.flags.polygon_fill && visible(f.layer) && on(ObjClass::Fills)
    }) {
        if take(&fill_box(f)) {
            out.push(f.id.into());
        }
    }
    for t in board
        .texts()
        .iter()
        .filter(|t| t.component.is_none() && !t.hidden && visible(t.layer) && on(ObjClass::Texts))
    {
        if take(&text_box(t)) {
            out.push(t.id.into());
        }
    }
    for r in board
        .regions()
        .iter()
        .filter(|r| free_region(r) && visible(r.layer) && on(region_class(r)))
    {
        if take(&region_box(r)) {
            out.push(r.id.into());
        }
    }
    // the components from left to right, at the same X in their order on the board (measured: commands that take the
    // selection one by one follow it)
    let mut comps: Vec<_> = (board.components().iter())
        .filter(|c| take(&component_box(board, c.id)))
        .collect();
    comps.sort_by_key(|c| c.position.x);
    out.extend(comps.iter().map(|c| ObjectId::from(c.id)));
    out
}

/// Corners of a dimension's value text box (anchor = bottom-left of the text, `rotation` counter-clockwise; width
/// estimated from the character count – the RefEDA Consolas advance is about half the height, UX baseline gap 8e).
fn dim_text_corners(t: &tr_model::DimText) -> [Point; 4] {
    let h = t.height as f64;
    let w = 0.55 * h * t.text.chars().count().max(1) as f64;
    let (s, c) = t.rotation.to_radians().sin_cos();
    let at = |x: f64, y: f64| {
        Point::new(
            t.position.x + (x * c - y * s).round() as Coord,
            t.position.y + (x * s + y * c).round() as Coord,
        )
    };
    [at(0.0, 0.0), at(w, 0.0), at(w, h), at(0.0, h)]
}

/// Every straight piece that is drawn for a dimension, its arcs in steps of 5 degrees, with the width.
fn dimension_strokes(d: &tr_model::Dimension) -> impl Iterator<Item = (Point, Point, Coord)> + '_ {
    let lines = d.lines.iter().map(|l| (l.start, l.end, l.width));
    let arcs = d.arcs.iter().flat_map(|a| {
        let p = a.points(5.0);
        let pieces: Vec<_> = p.windows(2).map(|w| (w[0], w[1], a.width)).collect();
        pieces
    });
    lines.chain(arcs)
}

/// Bounding box of a dimension: its generated lines (with their widths) and its value text box.
pub fn dimension_box(d: &tr_model::Dimension) -> Rect {
    let mut r = Rect::EMPTY;
    for (a, b, width) in dimension_strokes(d) {
        r = r.union(Rect::new(a, b).inflate(width / 2));
    }
    for t in d.texts() {
        for p in dim_text_corners(t) {
            r.include(p);
        }
    }
    r
}

/// The dimension under `p` (index into `Board::dimensions`, UX baseline gap 8e): one of its lines within `tol` (plus
/// half the line width) or inside its value text box, on a visible layer. The last drawn (highest index) wins.
pub fn dimension_at(
    board: &Board,
    p: Point,
    tol: Coord,
    visible: &dyn Fn(Layer) -> bool,
) -> Option<usize> {
    board
        .dimensions()
        .iter()
        .enumerate()
        .rev()
        .filter(|(_, d)| visible(d.layer) && crate::viewcfg::shown(ObjClass::Dimensions))
        .find(|(_, d)| {
            let on_line = dimension_strokes(d).any(|(a, b, width)| {
                let r = (tol + width / 2) as f64;
                seg_dist2(p, a, b) <= r * r
            });
            let in_text = d.texts().any(|t| {
                let c = dim_text_corners(t);
                // point in the (convex) text box: same side of every edge
                let side = |a: Point, b: Point| {
                    ((b.x - a.x) as f64) * ((p.y - a.y) as f64)
                        - ((b.y - a.y) as f64) * ((p.x - a.x) as f64)
                };
                let s: Vec<f64> = (0..4).map(|i| side(c[i], c[(i + 1) % 4])).collect();
                s.iter().all(|v| *v >= 0.0) || s.iter().all(|v| *v <= 0.0)
            });
            on_line || in_text
        })
        .map(|(k, _)| k)
}

/// Dimensions on visible layers that lie fully inside `area` (`touching` = false) or touch it (`touching` = true) –
/// the area selection's dimension part (UX baseline gap 8e).
pub fn dimensions_in_area(
    board: &Board,
    area: Rect,
    touching: bool,
    visible: &dyn Fn(Layer) -> bool,
) -> Vec<usize> {
    board
        .dimensions()
        .iter()
        .enumerate()
        .filter(|(_, d)| visible(d.layer) && crate::viewcfg::shown(ObjClass::Dimensions))
        .filter(|(_, d)| {
            if touching {
                dimension_strokes(d).any(|(a, b, _)| seg_touches(a, b, &area))
                    || d.texts().any(|t| {
                        let c = dim_text_corners(t);
                        (0..4).any(|i| seg_touches(c[i], c[(i + 1) % 4], &area))
                            || area.contains(c[0])
                    })
            } else {
                let r = dimension_box(d);
                !r.is_empty()
                    && r.min.x >= area.min.x
                    && r.min.y >= area.min.y
                    && r.max.x <= area.max.x
                    && r.max.y <= area.max.y
            }
        })
        .map(|(k, _)| k)
        .collect()
}

/// Selection overlay of the selected dimensions: a white frame around each (like [`paint_board_selection`]).
/// `delta` = offset of a drag in progress (the ghost frame follows the pointer).
pub fn paint_dimension_selection(
    painter: &Painter,
    view: &View,
    board: &Board,
    dims: &[usize],
    delta: Point,
) {
    for d in dims.iter().filter_map(|k| board.dimensions().get(*k)) {
        let r = dimension_box(d);
        if r.is_empty() {
            continue;
        }
        let a = view.to_screen(r.min + delta);
        let b = view.to_screen(r.max + delta);
        painter.rect_stroke(
            egui::Rect::from_two_pos(a, b).expand(2.0),
            0.0,
            Stroke::new(1.5, selection_color()),
            egui::StrokeKind::Outside,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tr_model::units::mil;
    use tr_model::BoardBuilder;

    /// The boxes of one pass over the board are the boxes component by component (Q-397): every kind of object alone,
    /// far from its component, then all of them, and a component without any.
    #[test]
    fn component_boxes_are_the_box_of_every_component() {
        const KINDS: usize = 5;
        let mut b = BoardBuilder::new(2, tr_model::units::mm(1.6));
        for k in 0..KINDS + 2 {
            let at = Point::new(mil(1000.0) * k as i64, mil(50.0));
            let c = b.add_component(&format!("U{k}"), "FP", at, 0.0, tr_model::Side::Top);
            let to = |kind: i64| Point::new(at.x + mil(100.0) * kind, at.y + mil(300.0));
            let has = |kind: usize| k == kind || k == KINDS;
            if has(0) {
                let shape = tr_model::PadShape::Simple {
                    kind: tr_model::PadShapeKind::Rect,
                    size_x: mil(35.0),
                    size_y: mil(30.0),
                    offset: Point::new(0, 0),
                };
                b.add_smd_pad(Some(c), "1", to(0), Layer::Copper(0), shape, None);
            }
            if has(1) {
                let t = b.add_track(Layer::Copper(0), to(1), to(2), mil(8.0), None);
                b.track_mut(t).unwrap().component = Some(c);
            }
            if has(2) {
                let a = b.add_arc(
                    Layer::Copper(0),
                    to(3),
                    mil(20.0),
                    0.0,
                    90.0,
                    mil(8.0),
                    None,
                );
                b.arc_mut(a).unwrap().component = Some(c);
            }
            if has(3) {
                let v = b.add_via(to(4), mil(24.0), mil(12.0), None);
                b.via_mut(v).unwrap().component = Some(c);
            }
            if has(4) {
                let (top, model) = (tr_model::Side::Top, tr_model::BodyModel::Extruded);
                let id = b.add_body(Some(c), Layer::Overlay(top), top, model, to(5), [0.0; 3], 0);
                let ring = [to(5), to(6), Point::new(to(6).x, to(6).y + mil(40.0))];
                b.body_mut(id).unwrap().outline = tr_model::shape::Contour::from_points(ring);
            }
        }
        let b = b.build();
        let all = component_boxes(&b);
        assert_eq!(all.len(), KINDS + 2);
        for (k, (id, r)) in all.into_iter().enumerate() {
            assert_eq!(r, component_box(&b, id), "U{k}");
            let place = b.component(id).unwrap().position;
            assert_eq!(r.contains(place), k == KINDS + 1, "U{k}: {r:?}");
        }
    }

    /// Q-473: a free 3D body is picked by its edge (within the tolerance) and is an area inside, the smaller of two
    /// nested ones first, never on a hidden layer; a body of a part still picks the part; the selection frame is the box
    /// of the outline.
    #[test]
    fn a_free_3d_body_is_picked_by_its_outline() {
        let mut b = BoardBuilder::new(2, tr_model::units::mm(1.6));
        let p = |x: f64, y: f64| Point::new(mil(x), mil(y));
        let (top, model) = (tr_model::Side::Top, tr_model::BodyModel::Extruded);
        let body = |b: &mut BoardBuilder, c, x0: f64, y0: f64, x1: f64, y1: f64| {
            let id = b.add_body(
                c,
                Layer::Mechanical(1),
                top,
                model.clone(),
                p(x0, y0),
                [0.0; 3],
                0,
            );
            let r = Rect::new(p(x0, y0), p(x1, y1));
            b.body_mut(id).unwrap().outline = tr_model::shape::Contour::rect(r);
            id
        };
        let big = body(&mut b, None, 0.0, 0.0, 400.0, 300.0);
        let small = body(&mut b, None, 100.0, 100.0, 200.0, 200.0);
        let u1 = b.add_component("U1", "FP", p(1000.0, 0.0), 0.0, top);
        let owned = body(&mut b, Some(u1), 950.0, -50.0, 1050.0, 50.0);
        let b = b.build();
        let all = |_: Layer| true;
        let tol = mil(5.0);
        let at = |x, y| pick_board(&b, p(x, y), tol, &all);
        assert_eq!(at(403.0, 150.0), Some(big.into()), "beside the edge");
        assert_eq!(at(397.0, 150.0), Some(big.into()));
        assert_eq!(at(420.0, 150.0), None);
        assert_eq!(at(50.0, 50.0), None, "inside it is an area");
        assert_eq!(at(1000.0, 0.0), Some(u1.into()), "the body of a part");
        let areas = |x, y| areas_at(&b, p(x, y), &all);
        assert_eq!(areas(50.0, 50.0), [ObjectId::from(big)]);
        assert_eq!(areas(150.0, 150.0), [small.into(), ObjectId::from(big)]);
        assert!(areas(403.0, 150.0).is_empty() && areas(1000.0, 0.0).is_empty());
        let none = |l: Layer| l != Layer::Mechanical(1);
        assert_eq!(pick_board(&b, p(400.0, 150.0), tol, &none), None);
        assert!(areas_at(&b, p(50.0, 50.0), &none).is_empty());
        let not_small = |id: ObjectId| id != small.into();
        let edge = p(100.0, 150.0);
        assert_eq!(pick_board(&b, edge, tol, &all), Some(small.into()));
        assert_eq!(pick_board_where(&b, edge, tol, &all, &not_small), None);
        assert_eq!(
            object_box(&b, small.into()),
            Rect::new(p(100.0, 100.0), p(200.0, 200.0))
        );
        assert!(!b.bodies().get(owned).unwrap().outline.is_empty());
    }

    /// Q-096 phase 7 (found by M1 step 11): two SMD pads 60 mil apart and a pick tolerance wider than the gap between
    /// them (a zoomed-out view) – the pad under the cursor is taken, and its net, not the first pad of the list.
    #[test]
    fn of_two_pads_within_the_tolerance_the_one_under_the_cursor_is_picked() {
        let mut b = BoardBuilder::new(2, 0);
        let p = |x: f64, y: f64| Point::new(mil(x), mil(y));
        let (n1, n2) = (b.net("A"), b.net("B"));
        let shape = || tr_model::PadShape::Simple {
            kind: tr_model::PadShapeKind::Rect,
            size_x: mil(35.0),
            size_y: mil(30.0),
            offset: Point::new(0, 0),
        };
        let top = Layer::Copper(0);
        b.add_smd_pad(None, "1", p(100.0, 100.0), top, shape(), Some(n1));
        b.add_smd_pad(None, "2", p(100.0, 160.0), top, shape(), Some(n2));
        b.add_smd_pad(None, "3", p(100.0, 220.0), top, shape(), None);
        let b = b.build();
        let tol = mil(50.0);
        let name = |x, y| pad_at(&b, p(x, y), tol, Some(top)).map(|pd| pd.name.clone());
        assert_eq!(name(100.0, 100.0).as_deref(), Some("1"));
        // on pad 2, 2 mil off its centre: pad 1's box widened by the tolerance holds the point too
        assert_eq!(name(102.0, 162.0).as_deref(), Some("2"));
        assert_eq!(net_at(&b, p(102.0, 162.0), tol, Some(top)), Some(n2));
        // between the pads, nearer to pad 2
        assert_eq!(name(100.0, 135.0).as_deref(), Some("2"));
        assert_eq!(name(100.0, 125.0).as_deref(), Some("1"));
        // on the pad without a net: the pad is that one; the net asked there is the nearest pad's that has one
        assert_eq!(name(100.0, 220.0).as_deref(), Some("3"));
        assert_eq!(net_at(&b, p(100.0, 220.0), tol, Some(top)), Some(n2));
        // the bottom layer has no pad here
        assert_eq!(
            pad_at(&b, p(100.0, 100.0), tol, Some(Layer::Copper(1))).map(|pd| pd.id),
            None
        );
    }

    /// Q-142 (ui-script q142gloss): a Shift+click on the middle of a short diagonal track whose end touches a longer
    /// track (within the pick tolerance of a zoomed-out view) takes the diagonal, not the first track of the list.
    #[test]
    fn of_two_tracks_within_the_tolerance_the_one_under_the_cursor_is_picked() {
        let mut b = BoardBuilder::new(2, 0);
        let p = |x: f64, y: f64| Point::new(mil(x), mil(y));
        let top = Layer::Copper(0);
        let w = mil(10.0);
        let long = b.add_track(top, p(0.0, 0.0), p(40.0, 0.0), w, None);
        let diag = b.add_track(top, p(40.0, 0.0), p(52.0, 12.0), w, None);
        let b = b.build();
        let tol = mil(10.0);
        let pick = |x, y| pick_board_where(&b, p(x, y), tol, &|_| true, &|_| true);
        assert_eq!(pick(46.0, 6.0), Some(diag.into()));
        assert_eq!(pick(30.0, 0.0), Some(long.into()));
        assert_eq!(pick(38.0, 1.0), Some(long.into()));
        assert_eq!(pick(46.0, 30.0), None);
    }

    /// UX baseline gaps 8b / 8c: free fills and strings have a selection box (frame + drag ghost) and are taken by an
    /// inside / touching area selection.
    #[test]
    fn fills_and_strings_have_a_box_and_join_area_selection() {
        let mut b = BoardBuilder::new(2, 0);
        let p = |x: f64, y: f64| Point::new(mil(x), mil(y));
        let f = b.add_fill(
            Layer::Copper(0),
            p(100.0, 100.0),
            p(300.0, 200.0),
            0.0,
            None,
        );
        let fr = b.add_fill(
            Layer::Copper(0),
            p(500.0, 100.0),
            p(700.0, 200.0),
            90.0,
            None,
        );
        let t = b.add_text(Layer::Copper(0), p(100.0, 400.0), mil(60.0), "AB");
        let b = b.build();
        assert_eq!(
            object_box(&b, f.into()),
            Rect::new(p(100.0, 100.0), p(300.0, 200.0))
        );
        // turned 90° about its centre (600,150): 100 wide, 200 high
        let r = object_box(&b, fr.into());
        assert!(
            (r.width() - mil(100.0)).abs() <= 2 && (r.height() - mil(200.0)).abs() <= 2,
            "{r:?}"
        );
        // "AB" at 60 mil: 2 × 45 mil wide, 60 high from the anchor
        assert_eq!(
            object_box(&b, t.into()),
            Rect::new(p(100.0, 400.0), p(190.0, 460.0))
        );
        let all = |_: Layer| true;
        let inside = in_area(&b, Rect::new(p(50.0, 50.0), p(350.0, 500.0)), false, &all);
        assert!(
            inside.contains(&f.into())
                && inside.contains(&t.into())
                && !inside.contains(&fr.into())
        );
        let crossing = Rect::new(p(250.0, 150.0), p(550.0, 160.0));
        assert!(!in_area(&b, crossing, false, &all).contains(&f.into()));
        let touch = in_area(&b, crossing, true, &all);
        assert!(touch.contains(&f.into()) && touch.contains(&fr.into()));
    }
}
