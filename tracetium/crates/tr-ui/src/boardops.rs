//! Board shape commands of Q-109 (Q-053 spec §12 E–G): Design › Move Board (the shape with everything on it),
//! Design › Modify Board Shape (a new piece of border drawn from the old border back to it) and Design › Board Shape ›
//! Create Primitives from Board Shape. Each function takes the [`LoadedBoard`] and has no window – the app glue, the
//! MCP tools and the tests call them. Reference behaviour from the documentation text only (no oracle lane): every
//! point not stated there is our own choice and named in the doc comment.

use crate::pour_edit;
use crate::project::LoadedBoard;
use tr_model::units::{Coord, Point};
use tr_model::{ArcEdge, Board, Contour, Layer, ObjectId, Vertex};

/// A point on the file's 1e-4 mil grid.
fn g(p: Point) -> Point {
    Point::new(crate::route::file_len(p.x), crate::route::file_len(p.y))
}

/// Distance from `p` to the outline `c` (arcs flattened within 1 µm).
fn dist_to(c: &Contour, p: Point) -> f64 {
    let pts = c.flatten(tr_model::units::UNITS_PER_UM);
    let n = pts.len();
    (0..n)
        .map(|i| seg_dist(pts[i], pts[(i + 1) % n], p).0)
        .fold(f64::MAX, f64::min)
}

/// Distance from `p` to the segment a–b and the parameter of the nearest point (0 … 1).
fn seg_dist(a: Point, b: Point, p: Point) -> (f64, f64) {
    let (dx, dy) = ((b.x - a.x) as f64, (b.y - a.y) as f64);
    let l2 = dx * dx + dy * dy;
    let t = if l2 == 0.0 {
        0.0
    } else {
        (((p.x - a.x) as f64 * dx + (p.y - a.y) as f64 * dy) / l2).clamp(0.0, 1.0)
    };
    let (qx, qy) = (a.x as f64 + t * dx, a.y as f64 + t * dy);
    (
        ((p.x as f64 - qx).powi(2) + (p.y as f64 - qy).powi(2)).sqrt(),
        t,
    )
}

/// Inside the outline or on it (within 1 µm) – what Move Board takes along.
fn on_board(c: &Contour, p: Point) -> bool {
    pour_edit::inside(c, p) || dist_to(c, p) <= tr_model::units::UNITS_PER_UM as f64
}

/// The free objects (and the indices of the free, non-associative dimensions) whose reference point lies inside the
/// board shape or on it: components by their position (their pads, primitives, texts and bodies go with them),
/// tracks / arcs by their middle, vias / pads / texts / bodies by their position, fills / regions / pours by the
/// centre of their box. OUR choice (the documentation says only "all contained objects").
pub fn contents(board: &Board) -> (Vec<ObjectId>, Vec<usize>) {
    let o = board.outline();
    let mid = |a: Point, b: Point| Point::new((a.x + b.x) / 2, (a.y + b.y) / 2);
    let mut ids: Vec<ObjectId> = Vec::new();
    for c in board.components().iter() {
        if on_board(o, c.position) {
            ids.push(c.id.into());
        }
    }
    for t in board.tracks().iter().filter(|t| t.component.is_none()) {
        if on_board(o, mid(t.start, t.end)) {
            ids.push(t.id.into());
        }
    }
    for a in board.arcs().iter().filter(|a| a.component.is_none()) {
        let m = ((a.start_angle + a.end_angle) / 2.0
            + if a.end_angle < a.start_angle {
                180.0
            } else {
                0.0
            })
        .to_radians();
        let r = a.radius as f64;
        let p = Point::new(
            a.center.x + (r * m.cos()) as Coord,
            a.center.y + (r * m.sin()) as Coord,
        );
        if on_board(o, p) {
            ids.push(a.id.into());
        }
    }
    for v in board.vias().iter().filter(|v| v.component.is_none()) {
        if on_board(o, v.position) {
            ids.push(v.id.into());
        }
    }
    for p in board.pads().iter().filter(|p| p.component.is_none()) {
        if on_board(o, p.position) {
            ids.push(p.id.into());
        }
    }
    for f in board.fills().iter().filter(|f| f.component.is_none()) {
        if on_board(o, mid(f.corner1, f.corner2)) {
            ids.push(f.id.into());
        }
    }
    for r in board
        .regions()
        .iter()
        .filter(|r| r.component.is_none() && r.pad.is_none())
    {
        let bb = pour_edit::outline_box(&r.shape.outer);
        if on_board(o, mid(bb.min, bb.max)) {
            ids.push(r.id.into());
        }
    }
    for p in board.polygons().iter() {
        let bb = pour_edit::outline_box(&p.outline);
        if on_board(o, mid(bb.min, bb.max)) {
            ids.push(p.id.into());
        }
    }
    for t in board.texts().iter().filter(|t| t.component.is_none()) {
        if on_board(o, t.position) {
            ids.push(t.id.into());
        }
    }
    for b in board.bodies().iter().filter(|b| b.component.is_none()) {
        if on_board(o, b.position) {
            ids.push(b.id.into());
        }
    }
    let dims = (0..board.dimensions().len())
        .filter(|&k| !board.dimension_is_associative(k))
        .filter(|&k| {
            board.dimensions()[k]
                .lines
                .first()
                .is_some_and(|l| on_board(o, l.start))
        })
        .collect();
    (ids, dims)
}

/// Design › Move Board: the board shape (with its board cutouts) and everything [`contents`] lists move so that
/// the lower-left corner of the outline's box lands on `at` (file grid). ONE undo step "Move Board"; pours keep
/// their copper (moved with them – nothing is poured again). `None` when the board would stay where it is.
/// Returns the Messages line.
pub fn move_board(lb: &mut LoadedBoard, at: Point) -> Option<String> {
    let o = lb.board().outline().clone();
    let d = g(at) - g(o.bbox().min);
    if d == Point::ORIGIN {
        return None;
    }
    let (ids, dims) = contents(lb.board());
    let kept: Vec<(ObjectId, Contour)> = lb
        .board()
        .shape()
        .cutouts
        .iter()
        .map(|(id, c)| (ObjectId(id.0), c.clone()))
        .collect();
    let n = ids.len() + dims.len();
    let pours: Vec<tr_model::PolygonId> = ids
        .iter()
        .filter(|i| lb.board().kind_of(**i) == Some(tr_model::ObjKind::Polygon))
        .map(|i| tr_model::PolygonId(i.0))
        .collect();
    let shape = move |b: &mut tr_model::BoardBuilder| {
        b.outline(o.translated(d));
        for (id, c) in &kept {
            b.remove(*id);
            b.add_cutout(c.translated(d));
        }
        // the moved copper in the orientation the fill records store (outer clockwise, holes counter-clockwise)
        for id in &pours {
            if let Some(p) = b.polygon_mut(*id) {
                if let Some(f) = p.fill.as_mut() {
                    for sh in f.iter_mut() {
                        sh.outer = sh.outer.cw();
                        for h in sh.holes.iter_mut() {
                            *h = h.ccw();
                        }
                    }
                }
            }
        }
    };
    if n == 0 {
        lb.ed.edit_with("Move Board", shape);
    } else {
        let depth = lb.ed.undo_depth();
        lb.ed.move_with_dimensions(&ids, &dims, d, "Move Board");
        if lb.ed.undo_depth() > depth {
            lb.ed.amend_last(shape);
        } else {
            lb.ed.edit_with("Move Board", shape);
        }
    }
    pour_edit::note_cutouts(lb);
    Some(format!(
        "Move Board: the board shape and {n} object(s) on it moved by ({:.3}, {:.3}) mm",
        tr_model::units::to_mm(d.x),
        tr_model::units::to_mm(d.y)
    ))
}

// ------------------------------------------------------------------------------------------- Modify Board Shape

/// How close (model units) a click must be to the border to start or end Modify Board Shape: 5 screen pixels are
/// turned into this by the caller; the functions take it as an argument.
pub type Reach = Coord;

/// The edge of `c` nearest to `p` within `reach`: (edge index, the point on the edge – projected onto the circle of
/// an arc edge, file grid).
pub fn border_hit(c: &Contour, p: Point, reach: Reach) -> Option<(usize, Point)> {
    let n = c.vertices.len();
    let mut best: Option<(f64, usize, Point)> = None;
    for i in 0..n {
        let v = c.vertices[i];
        let next = c.vertices[(i + 1) % n].p;
        let (dist, q) = match v.arc {
            None => {
                let (dd, t) = seg_dist(v.p, next, p);
                let q = Point::new(
                    v.p.x + ((next.x - v.p.x) as f64 * t).round() as Coord,
                    v.p.y + ((next.y - v.p.y) as f64 * t).round() as Coord,
                );
                (dd, q)
            }
            Some(a) => {
                // the flattened arc tells whether p is near it; the point is projected onto the circle
                let pts: Vec<Point> = std::iter::once(v.p)
                    .chain(tr_model::shape::arc_points(
                        a.center,
                        v.p,
                        next,
                        a.ccw,
                        tr_model::units::UNITS_PER_UM,
                    ))
                    .chain(std::iter::once(next))
                    .collect();
                let dd = pts
                    .windows(2)
                    .map(|w| seg_dist(w[0], w[1], p).0)
                    .fold(f64::MAX, f64::min);
                let r = (v.p - a.center).len();
                let dv = p - a.center;
                let l = dv.len().max(1.0);
                let q = Point::new(
                    a.center.x + (dv.x as f64 * r / l).round() as Coord,
                    a.center.y + (dv.y as f64 * r / l).round() as Coord,
                );
                (dd, q)
            }
        };
        if dist <= reach as f64 && best.is_none_or(|b| dist < b.0) {
            best = Some((dist, i, g(q)));
        }
    }
    best.map(|(_, i, q)| (i, q))
}

/// `c` with the point `q` on edge `i` as a vertex of its own (an arc edge is split into two arcs of the same
/// circle); the index of the vertex at `q`. A `q` on a corner is that corner.
fn split_at(c: &Contour, i: usize, q: Point) -> (Contour, usize) {
    let n = c.vertices.len();
    if c.vertices[i].p == q {
        return (c.clone(), i);
    }
    if c.vertices[(i + 1) % n].p == q {
        return (c.clone(), (i + 1) % n);
    }
    let mut v = c.vertices.clone();
    let arc = v[i].arc;
    v.insert(i + 1, Vertex { p: q, arc });
    (Contour { vertices: v }, i + 1)
}

/// The new outline of Modify Board Shape for the clicked `chain` (first and last point on the border; `reach` =
/// how far a click may be from it): the two outlines made of the chain and one of the two border paths between its
/// ends – the LARGER one is kept. A chain outside the board so adds the area between it and the border; a chain
/// inside cuts off the smaller piece. Refused with the reason: ends not on the border, the same point twice, a chain
/// partly inside and partly outside, a result that crosses itself.
pub fn modified_shape(board: &Board, chain: &[Point], reach: Reach) -> Result<Contour, String> {
    let v: Vec<Vertex> = chain.iter().map(|p| Vertex::line(*p)).collect();
    modified_shape_v(board, &v, reach)
}

/// [`modified_shape`] for a chain placed with corner modes (Q-126): vertex `i`'s arc is the edge from it to vertex
/// `i + 1` (the outline editor's convention), so 45° / 90° corners with arcs become arc edges of the new outline.
/// The first and last vertex must lie on the border; the corners between are put on the file grid, an arc centre
/// too.
pub fn modified_shape_v(board: &Board, chain: &[Vertex], reach: Reach) -> Result<Contour, String> {
    if chain.len() < 2 {
        return Err("click at least one corner between the start and the end on the border".into());
    }
    let o = board.outline();
    let last = chain.len() - 1;
    let (Some((ia, qa)), Some((ib, qb))) = (
        border_hit(o, chain[0].p, reach),
        border_hit(o, chain[last].p, reach),
    ) else {
        return Err("the new border must start and end on the board border".into());
    };
    if qa == qb {
        return Err("the new border starts and ends in the same point".into());
    }
    let ga = |a: tr_model::ArcEdge| tr_model::ArcEdge {
        center: g(a.center),
        ..a
    };
    let mut path: Vec<Vertex> = Vec::with_capacity(chain.len());
    for (k, v) in chain.iter().enumerate() {
        let p = match k {
            0 => qa,
            k if k == last => qb,
            _ => g(v.p),
        };
        let arc = if k == last { None } else { v.arc.map(ga) };
        if let Some(prev) = path.last_mut() {
            if prev.p == p {
                // a zero-length edge: the later vertex's outgoing edge stays
                prev.arc = arc;
                continue;
            }
        }
        path.push(Vertex { p, arc });
    }
    if path.len() < 2 {
        return Err("the new border has no length".into());
    }
    // inside / outside: the middle of every piece of the chain (arcs split into chords; a piece ON the border
    // counts as neither)
    let tol = tr_model::units::UNITS_PER_UM;
    let (mut ins, mut outs) = (0, 0);
    for w in path.windows(2) {
        let mut pts = vec![w[0].p];
        if let Some(a) = w[0].arc {
            pts.extend(tr_model::shape::arc_points(
                a.center, w[0].p, w[1].p, a.ccw, tol,
            ));
        }
        pts.push(w[1].p);
        for s in pts.windows(2) {
            let m = Point::new((s[0].x + s[1].x) / 2, (s[0].y + s[1].y) / 2);
            if dist_to(o, m) <= tol as f64 {
                continue;
            }
            if pour_edit::inside(o, m) {
                ins += 1;
            } else {
                outs += 1;
            }
        }
    }
    if ins > 0 && outs > 0 {
        return Err(
            "the new border runs partly inside and partly outside the board – draw it on one side"
                .into(),
        );
    }
    if ins == 0 && outs == 0 {
        return Err("the new border runs along the old one – nothing changes".into());
    }
    // put both ends into the outline as vertices: the later one along the outline first, so the earlier edge
    // index stays valid; then both are found by position
    let later_a = ia > ib || (ia == ib && dist_along(o, ia, qa) > dist_along(o, ib, qb));
    let c1 = if later_a {
        let (c, _) = split_at(o, ia, qa);
        split_at(&c, ib, qb).0
    } else {
        let (c, _) = split_at(o, ib, qb);
        split_at(&c, ia, qa).0
    };
    let find = |p: Point| c1.vertices.iter().position(|v| v.p == p);
    let (Some(ka), Some(kb)) = (find(qa), find(qb)) else {
        return Err("the new border must start and end on the board border".into());
    };
    let n = c1.vertices.len();
    let border = |from: usize, to: usize| -> Vec<Vertex> {
        // the border vertices from `from` forward to `to`, `from` included (with its outgoing edge), `to` excluded
        let mut v = Vec::new();
        let mut k = from;
        while k != to {
            v.push(c1.vertices[k]);
            k = (k + 1) % n;
        }
        v
    };
    // A: chain qa → qb, then the border from qb forward back to qa
    let mut a: Vec<Vertex> = path[..path.len() - 1].to_vec();
    a.extend(border(kb, ka));
    // B: chain qb → qa (an arc edge reversed: the same centre, the other turn, on the edge's other end), then the
    // border from qa forward back to qb
    let mut b: Vec<Vertex> = (1..path.len())
        .rev()
        .map(|j| Vertex {
            p: path[j].p,
            arc: path[j - 1]
                .arc
                .map(|e| tr_model::ArcEdge { ccw: !e.ccw, ..e }),
        })
        .collect();
    b.extend(border(ka, kb));
    let a = Contour { vertices: a }.normalised();
    let b = Contour { vertices: b }.normalised();
    let pick = if a.signed_area().abs() >= b.signed_area().abs() {
        a
    } else {
        b
    };
    if pick.len() < 3 || !pick.is_simple(tr_model::units::UNITS_PER_NM) {
        return Err("the new outline would cross itself".into());
    }
    Ok(pick)
}

/// Position of `q` along edge `i` (for ordering two points on the same edge).
fn dist_along(c: &Contour, i: usize, q: Point) -> f64 {
    (q - c.vertices[i].p).len()
}

/// Design › Modify Board Shape put down: the new outline replaces the board shape through the Q-043 path (file grid,
/// pours at the edge poured again or listed, objects left outside reported). One undo step "Modify Board Shape".
pub fn modify_board_shape(
    lb: &mut LoadedBoard,
    chain: &[Point],
    reach: Reach,
    auto_repour: bool,
) -> Result<String, String> {
    let v: Vec<Vertex> = chain.iter().map(|p| Vertex::line(*p)).collect();
    modify_board_shape_v(lb, &v, reach, auto_repour)
}

/// [`modify_board_shape`] for a chain placed with corner modes ([`modified_shape_v`], Q-126).
pub fn modify_board_shape_v(
    lb: &mut LoadedBoard,
    chain: &[Vertex],
    reach: Reach,
    auto_repour: bool,
) -> Result<String, String> {
    let c = modified_shape_v(lb.board(), chain, reach)?;
    let before = lb.board().outline().signed_area().abs();
    let touched = pour_edit::commit_board_shape(
        &mut lb.ed,
        crate::outline_edit::on_file_grid(&c),
        auto_repour,
        "Modify Board Shape",
    );
    if !auto_repour {
        lb.modified_pours.extend(touched);
    }
    let after = lb.board().outline().signed_area().abs();
    let mm2 = (tr_model::units::UNITS_PER_MM as f64).powi(2);
    let mut m = format!(
        "Modify Board Shape: {} {:.3} mm²",
        if after >= before { "added" } else { "removed" },
        (after - before).abs() / mm2
    );
    if let Some(out) = pour_edit::outside_message(lb.board()) {
        m.push_str(". ");
        m.push_str(&out);
    }
    Ok(m)
}

// ------------------------------------------------------------------------- Create Primitives from Board Shape

/// The options of the Line/Arc Primitives From Board Shape window.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PrimOpts {
    pub width: Coord,
    pub layer: Layer,
    pub include_cutouts: bool,
    /// The lines' edges touch the outline (the line runs half its width outside the board; around a cutout half
    /// its width inside the hole) instead of their centre lines.
    pub route_tool_outline: bool,
    /// Free lines / arcs without a net on the target layer are deleted first.
    pub delete_existing: bool,
}

/// The centre-line contours the primitives follow: the outline (and the board cutouts when asked), moved outward by
/// half the width with Route Tool Outline (round corners – the path of a round tool; arc edges stay arcs).
pub fn primitive_paths(board: &Board, o: &PrimOpts) -> Vec<Contour> {
    let tol = tr_model::units::UNITS_PER_UM;
    let mut out: Vec<Contour> = Vec::new();
    let hw = o.width / 2;
    let outline = board.outline();
    if o.route_tool_outline && hw > 0 {
        out.extend(tr_geom::outline_ops::grown(outline, hw, tol));
    } else {
        out.push(outline.clone());
    }
    if o.include_cutouts {
        for (_, c) in board.board_cutouts() {
            if o.route_tool_outline && hw > 0 {
                out.extend(tr_geom::outline_ops::grown(c, -hw, tol));
            } else {
                out.push(c.clone());
            }
        }
    }
    out
}

/// Design › Board Shape › Create Primitives from Board Shape: a track per straight edge and an arc per arc edge of
/// [`primitive_paths`] on `o.layer` (no net, `o.width`), ONE undo step; with Delete Existing the free net-less tracks
/// and arcs of that layer go first (same step). Returns the Messages line.
pub fn primitives_from_shape(lb: &mut LoadedBoard, o: PrimOpts) -> Result<String, String> {
    if o.width <= 0 {
        return Err("the width must be greater than 0".into());
    }
    if o.route_tool_outline {
        let b = lb.board();
        let outline = Contour::rect(b.outline().bbox().inflate(o.width));
        let cutouts = b.board_cutouts().filter(|_| o.include_cutouts);
        let all = cutouts.map(|(_, c)| c).chain([&outline]);
        if let Some(why) = crate::pour_left::contours_refused("the board shape", all) {
            return Err(why);
        }
    }
    let paths = primitive_paths(lb.board(), &o);
    if paths.iter().all(|c| c.len() < 2) {
        return Err("the board has no shape".into());
    }
    let old: Vec<ObjectId> = if o.delete_existing {
        let b = lb.board();
        b.tracks()
            .iter()
            .filter(|t| t.layer == o.layer && t.net.is_none() && t.component.is_none())
            .map(|t| t.id.into())
            .chain(
                b.arcs()
                    .iter()
                    .filter(|a| a.layer == o.layer && a.net.is_none() && a.component.is_none())
                    .map(|a| a.id.into()),
            )
            .collect()
    } else {
        Vec::new()
    };
    let deleted = old.len();
    let (mut nt, mut na) = (0usize, 0usize);
    for c in &paths {
        let n = c.vertices.len();
        for i in 0..n {
            if c.vertices[i].arc.is_some() {
                na += 1;
            } else if c.vertices[i].p != c.vertices[(i + 1) % n].p {
                nt += 1;
            }
        }
    }
    let lay = o.layer;
    let w = o.width;
    lb.ed
        .edit_with("Create Primitives from Board Shape", move |b| {
            for id in &old {
                if b.board().kind_of(*id).is_some() {
                    b.remove(*id);
                }
            }
            for c in &paths {
                let n = c.vertices.len();
                for i in 0..n {
                    let v = c.vertices[i];
                    let next = c.vertices[(i + 1) % n].p;
                    match v.arc {
                        None if v.p != next => {
                            b.add_track(lay, g(v.p), g(next), w, None);
                        }
                        None => {}
                        Some(ArcEdge { center, ccw }) => {
                            let ang = |q: Point| {
                                ((q.y - center.y) as f64)
                                    .atan2((q.x - center.x) as f64)
                                    .to_degrees()
                                    .rem_euclid(360.0)
                            };
                            let (s, e) = if ccw {
                                (ang(v.p), ang(next))
                            } else {
                                (ang(next), ang(v.p))
                            };
                            let r = crate::route::file_len((v.p - center).len().round() as Coord);
                            b.add_arc(lay, g(center), r, s, e, w, None);
                        }
                    }
                }
            }
        });
    let mut m = format!(
        "Create Primitives from Board Shape: {nt} track(s) and {na} arc(s) on {}",
        lb.board().stackup().layer_name(lay)
    );
    if deleted > 0 {
        m.push_str(&format!(
            "; {deleted} net-less line(s) / arc(s) of the layer deleted first"
        ));
    }
    Ok(m)
}

// --------------------------------------------------------------------- Define Board Shape from 3D Body

/// The 3D body under `at`: the smallest body whose outline (its projection onto the board, as stored with the body)
/// holds the point.
pub fn body_under(board: &Board, at: Point) -> Option<tr_model::BodyId> {
    board
        .bodies()
        .iter()
        .filter(|b| b.outline.len() >= 3 && pour_edit::inside(&b.outline, at))
        .min_by(|a, b| {
            a.outline
                .signed_area()
                .abs()
                .total_cmp(&b.outline.signed_area().abs())
        })
        .map(|b| b.id)
}

/// Design › Board Shape › Define Board Shape from 3D Body put down: the clicked body's outline – its projection onto
/// the board as stored with the body, for an extruded body and a STEP model alike – becomes the board shape (the
/// Q-043 path: file grid, rigid-flex refused by the caller, pours at the edge poured again or listed). DEVIATION
/// named: the reference picks a planar face of the model in the 3D view and offers to align / hide the body; ours
/// takes the body's silhouette and changes nothing on the body.
pub fn shape_from_body(
    lb: &mut LoadedBoard,
    at: Point,
    auto_repour: bool,
) -> Result<String, String> {
    let Some(id) = body_under(lb.board(), at) else {
        return Err("click inside a 3D body".into());
    };
    let body = lb
        .board()
        .bodies()
        .get(id)
        .cloned()
        .ok_or("the 3D body is gone")?;
    let outline = crate::outline_edit::on_file_grid(&body.outline).normalised();
    if outline.len() < 3 || !outline.is_simple(tr_model::units::UNITS_PER_NM) {
        return Err("the body's outline does not enclose an area".into());
    }
    let touched = pour_edit::commit_board_shape(
        &mut lb.ed,
        outline,
        auto_repour,
        "Define Board Shape from 3D Body",
    );
    if !auto_repour {
        lb.modified_pours.extend(touched);
    }
    let bb = lb.board().outline().bbox();
    let owner = body
        .component
        .and_then(|c| lb.board().component(c).map(|c| c.designator.clone()))
        .map(|d| format!(" of {d}"))
        .unwrap_or_default();
    let mut m = format!(
        "Define Board Shape from 3D Body: the board is the outline of the 3D body{owner} ({:.3} × {:.3} mm)",
        tr_model::units::to_mm(bb.width()),
        tr_model::units::to_mm(bb.height())
    );
    if let Some(out) = pour_edit::outside_message(lb.board()) {
        m.push_str(". ");
        m.push_str(&out);
    }
    Ok(m)
}

// ------------------------------------------------------------------------------------------------- app glue

/// State of the Line/Arc Primitives From Board Shape window.
#[derive(Debug, Clone)]
pub struct PrimDialog {
    pub doc: String,
    pub width: String,
    pub layer: Layer,
    pub include_cutouts: bool,
    pub route_tool_outline: bool,
    pub delete_existing: bool,
}

impl PrimDialog {
    /// Start values: 10 mil on Mechanical 1, cutouts included (OUR start values – the reference's are UNVERIFIED).
    pub fn new(doc: &str) -> PrimDialog {
        PrimDialog {
            doc: doc.to_string(),
            width: "10mil".into(),
            layer: Layer::Mechanical(1),
            include_cutouts: true,
            route_tool_outline: false,
            delete_existing: false,
        }
    }
}

impl crate::TracetiumApp {
    /// Start Move Board / Modify Board Shape on `doc` (refused on a rigid-flex board like the other board shape
    /// commands).
    pub fn board_tool_q109(&mut self, ctx: &egui::Context, doc: &str, tool: crate::Tool) {
        if let Some(why) = self.board_shape_refused(doc) {
            self.messages.push(format!("{}: {why}", tool.name()));
            return;
        }
        ctx.data_mut(|d| d.remove::<bool>(egui::Id::new(("bshape_edit", doc))));
        if let Some(p) = self.project.as_mut() {
            p.board_selection.remove(doc);
        }
        self.tool = Some(tool);
    }

    /// The click / Enter of Move Board.
    pub fn move_board_here(&mut self, doc: &str, at: Point) {
        let Some(Some(Ok(lb))) = self.project.as_mut().map(|p| p.boards.get_mut(doc)) else {
            return;
        };
        let m = move_board(lb, at).unwrap_or_else(|| {
            "Move Board: the board is where it was – nothing changed".to_string()
        });
        self.messages.push(m);
    }

    /// The click of Define Board Shape from 3D Body.
    pub fn shape_from_body_here(&mut self, doc: &str, at: Point) {
        let auto = !self.board_defaults.no_auto_repour;
        let Some(Some(Ok(lb))) = self.project.as_mut().map(|p| p.boards.get_mut(doc)) else {
            return;
        };
        let m = match shape_from_body(lb, at, auto) {
            Ok(m) => m,
            Err(e) => format!("Define Board Shape from 3D Body: {e} – nothing changed"),
        };
        self.messages.push(m);
    }

    /// The last click of Modify Board Shape.
    pub fn modify_board_shape_here(&mut self, doc: &str, pts: &[Vertex], reach: Reach) {
        let auto = !self.board_defaults.no_auto_repour;
        let Some(Some(Ok(lb))) = self.project.as_mut().map(|p| p.boards.get_mut(doc)) else {
            return;
        };
        let m = match modify_board_shape_v(lb, pts, reach, auto) {
            Ok(m) => m,
            Err(e) => format!("Modify Board Shape: {e} – nothing changed"),
        };
        self.messages.push(m);
    }

    /// The Line/Arc Primitives From Board Shape window: Width, Layer, Include Cutouts, Include layer stack regions
    /// (disabled – no rigid-flex regions here), Route Tool Outline, Delete Existing Non-Net Lines/Arcs On Layer;
    /// OK (Enter) makes the primitives, Cancel / Esc / × closes.
    pub(crate) fn prims_window(&mut self, ui: &mut egui::Ui) {
        let Some(mut d) = self.prims_dialog.clone() else {
            return;
        };
        let names: Vec<(Layer, String)> =
            match self.project.as_ref().and_then(|p| p.boards.get(&d.doc)) {
                Some(Ok(lb)) => {
                    let b = lb.board();
                    let mut ls: Vec<Layer> = (0..b.copper_count()).map(Layer::Copper).collect();
                    ls.extend((1..=16).map(Layer::Mechanical));
                    ls.push(Layer::KeepOut);
                    ls.push(Layer::Overlay(tr_model::Side::Top));
                    ls.push(Layer::Overlay(tr_model::Side::Bottom));
                    ls.into_iter()
                        .map(|l| (l, b.stackup().layer_name(l)))
                        .collect()
                }
                _ => {
                    self.prims_dialog = None;
                    return;
                }
            };
        let mut open = true;
        let (mut ok, mut cancel) = (false, false);
        crate::dialog_window(ui.ctx(), "Line/Arc Primitives From Board Shape")
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .show(ui.ctx(), |ui| {
                egui::Grid::new("prims_from_shape")
                    .num_columns(2)
                    .show(ui, |ui| {
                        ui.label("Width");
                        ui.text_edit_singleline(&mut d.width);
                        ui.end_row();
                        ui.label("Layer");
                        let shown = names
                            .iter()
                            .find(|(l, _)| *l == d.layer)
                            .map(|(_, n)| n.clone())
                            .unwrap_or_default();
                        egui::ComboBox::from_id_salt("prims_layer")
                            .selected_text(shown)
                            .height(320.0)
                            .show_ui(ui, |ui| {
                                for (l, n) in &names {
                                    ui.selectable_value(&mut d.layer, *l, n);
                                }
                            });
                        ui.end_row();
                    });
                ui.checkbox(&mut d.include_cutouts, "Include Cutouts");
                ui.add_enabled(
                    false,
                    egui::Checkbox::new(&mut false, "Include layer stack regions"),
                )
                .on_disabled_hover_text("This board has no layer stack regions (rigid-flex).");
                ui.checkbox(&mut d.route_tool_outline, "Route Tool Outline");
                ui.checkbox(
                    &mut d.delete_existing,
                    "Delete Existing Non-Net Lines/Arcs On Layer",
                );
                ui.horizontal(|ui| {
                    ok = ui.button("OK").clicked();
                    cancel = ui.button("Cancel").clicked();
                });
                if ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                    ok = true;
                }
                if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                    cancel = true;
                }
            });
        if !open || cancel {
            self.prims_dialog = None;
            return;
        }
        if ok {
            let width = crate::parse_length(&d.width, tr_model::units::UNITS_PER_MIL)
                .map(crate::route::file_len);
            let Some(width) = width.filter(|w| *w > 0) else {
                self.messages.push(format!(
                    "Create Primitives from Board Shape: \"{}\" is not a width",
                    d.width
                ));
                self.prims_dialog = Some(d);
                return;
            };
            let opts = PrimOpts {
                width,
                layer: d.layer,
                include_cutouts: d.include_cutouts,
                route_tool_outline: d.route_tool_outline,
                delete_existing: d.delete_existing,
            };
            self.prims_dialog = None;
            let doc = d.doc.clone();
            if let Some(Some(Ok(lb))) = self.project.as_mut().map(|p| p.boards.get_mut(&doc)) {
                let m = match primitives_from_shape(lb, opts) {
                    Ok(m) => m,
                    Err(e) => format!("Create Primitives from Board Shape: {e}"),
                };
                self.messages.push(m);
            }
            return;
        }
        self.prims_dialog = Some(d);
    }
}
