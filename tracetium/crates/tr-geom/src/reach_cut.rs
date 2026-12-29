//! The board with its far objects cut to the surroundings of a pour: where the zone of a pour starts that was computed
//! while such an object still lay in the range of the polygon engine.
use crate::boolean::{GRID, LIM};
use crate::model::{is_keepout_for, pour_opts, pour_tol, ring_of, zone_of, ModelClearance};
use crate::reach::{far_objects, in_reach, without};
use tr_model::units::{Coord, Point, Rect};
use tr_model::{
    ArcId, Board, BoardBuilder, Contour, FillId, KeepoutGeom, KeepoutId, Polygon, RegionId,
    RegionKind, Shape, TrackId,
};

/// Farthest coordinate the engine takes.
const FAR: Coord = LIM * GRID;

/// The surroundings of a pour that far objects are cut to: a square, and of it what lies in range.
struct Window {
    at: Point,
    half: Coord,
}

impl Window {
    /// Twice what the pour looks at, so that a cut never shows in its zone.
    fn of(b: &Board, p: &Polygon) -> Window {
        let bb = p.outline.bbox();
        let reach = crate::pour::pour_reach(&ModelClearance::new(b), &pour_opts(b, p));
        let size = (bb.max.x - bb.min.x).max(bb.max.y - bb.min.y);
        Window {
            at: bb.center(),
            half: (size / 2)
                .saturating_add(reach.saturating_mul(2))
                .saturating_add(tr_model::units::mm(1.0)),
        }
    }

    fn rect(&self) -> Rect {
        Rect::new(self.at, self.at).inflate(self.half)
    }
}

/// The boxes the lattice of the hatched pour `p` can be anchored at, when an object that leaves the range of the
/// polygon engine lies in or beside it: the box of its zone without these objects, with them cut to the surroundings of
/// the pour, and the box of the copper it has (some of them came after the pour, others were there).
pub fn lattice_boxes(b: &Board, p: &Polygon) -> Vec<Rect> {
    let tol = pour_tol(p.settings.arc_tolerance);
    let zone = |b: &Board| {
        let z = zone_of(b, p, tol).bbox;
        Rect::new(z.min, z.max)
    };
    let copper = p.fill.iter().flatten();
    let copper = copper.fold(Rect::EMPTY, |r, s| r.union(s.outer.bbox()));
    let far = far_objects(b);
    let mut out: Vec<Rect> = Vec::new();
    for r in [
        zone(&without(b, &far)),
        zone(&cut_to(b, &Window::of(b, p))),
        copper,
    ] {
        if !r.is_empty() && !out.contains(&r) {
            out.push(r);
        }
    }
    out
}

/// `b` with the part of its far objects that lies in `w`, as far as it shapes the zone of a pour (cut-outs and
/// keep-outs); the other far objects are left out. For computing only: never write it to a file.
fn cut_to(b: &Board, w: &Window) -> Board {
    let far = far_objects(b);
    let mut e = BoardBuilder::from_board(b.clone());
    let mut gone = Vec::new();
    for f in far {
        if !cut_object(b, &mut e, f.id.0, w) {
            gone.push(f);
        }
    }
    without(&e.build(), &gone)
}

/// Cut the object `id` of `b` to `w` in `e`; `false`: it goes (nothing of it shapes a zone, or its part is added).
fn cut_object(b: &Board, e: &mut BoardBuilder, id: u64, w: &Window) -> bool {
    let guards = |layer, flags: &tr_model::PrimFlags| is_keepout_for(layer, flags, None);
    if let Some(r) = b.region(RegionId(id)) {
        let cutout = matches!(r.kind, RegionKind::PolygonCutout | RegionKind::BoardCutout);
        let shape = (cutout || guards(r.layer, &r.flags)).then(|| cut_shape(&r.shape, w));
        return match (shape.flatten(), e.region_mut(r.id)) {
            (Some(s), Some(x)) => {
                x.shape = s;
                true
            }
            _ => false,
        };
    }
    if let Some((id, c)) = b.board_cutouts().find(|(x, _)| x.0 == id) {
        e.remove(id);
        if let Some(c) = cut_contour(c, w) {
            e.add_cutout(c);
        }
        return true;
    }
    if let Some(k) = b.keepouts().iter().find(|k| k.id == KeepoutId(id)) {
        let parts: Vec<KeepoutGeom> = match &k.geom {
            KeepoutGeom::Area(s) => cut_shape(s, w).map(KeepoutGeom::Area).into_iter().collect(),
            KeepoutGeom::Track { start, end, width } => cut_line(*start, *end, *width / 2, w)
                .map(|(start, end)| KeepoutGeom::Track {
                    start,
                    end,
                    width: *width,
                })
                .into_iter()
                .collect(),
            KeepoutGeom::Arc {
                center,
                radius,
                start_angle,
                end_angle,
                width,
            } => cut_arc(*center, *radius, (*start_angle, *end_angle), *width)
                .into_iter()
                .map(|(start_angle, end_angle)| KeepoutGeom::Arc {
                    center: *center,
                    radius: *radius,
                    start_angle,
                    end_angle,
                    width: *width,
                })
                .collect(),
        };
        e.remove(k.id);
        for geom in parts {
            e.add_keepout(k.layers.clone(), geom, k.restrict);
        }
        return true;
    }
    if let Some(t) = b.track(TrackId(id)).filter(|t| guards(t.layer, &t.flags)) {
        let line = cut_line(t.start, t.end, t.width / 2, w);
        return match (line, e.track_mut(t.id)) {
            (Some((start, end)), Some(x)) => {
                (x.start, x.end) = (start, end);
                true
            }
            _ => false,
        };
    }
    if let Some(a) = b.arc(ArcId(id)).filter(|a| guards(a.layer, &a.flags)) {
        let parts = cut_arc(a.center, a.radius, (a.start_angle, a.end_angle), a.width);
        for (start, end) in parts {
            let new = e.add_arc(a.layer, a.center, a.radius, start, end, a.width, a.net);
            if let Some(x) = e.arc_mut(new) {
                (x.flags, x.component) = (a.flags, a.component);
            }
        }
        return false;
    }
    if let Some(f) = b.fill(FillId(id)).filter(|f| guards(f.layer, &f.flags)) {
        if f.rotation == 0.0 {
            let (r, w) = (Rect::new(f.corner1, f.corner2), w.rect());
            let min = Point::new(r.min.x.max(w.min.x), r.min.y.max(w.min.y));
            let max = Point::new(r.max.x.min(w.max.x), r.max.y.min(w.max.y));
            let part = Rect { min, max };
            return match e.fill_mut(f.id) {
                Some(x) if min.x < max.x && min.y < max.y && in_reach(part) => {
                    (x.corner1, x.corner2) = (min, max);
                    true
                }
                _ => false,
            };
        }
        if let Some(c) = cut_contour(&f.contour(), w) {
            let new = e.add_region(f.layer, Shape::new(c), RegionKind::Copper, f.net);
            if let Some(x) = e.region_mut(new) {
                (x.flags, x.component) = (f.flags, f.component);
            }
        }
    }
    false
}

fn cut_contour(c: &Contour, w: &Window) -> Option<Contour> {
    let ring = ring_of(c, GRID).into_iter().map(|p| p - w.at).collect();
    let ring = crate::range::clip_ring_to(ring, w.half);
    let ring = crate::range::clip_ring(ring.into_iter().map(|p| p + w.at).collect());
    (!ring.is_empty()).then(|| Contour::from_points(ring))
}

fn cut_shape(s: &Shape, w: &Window) -> Option<Shape> {
    let mut out = Shape::new(cut_contour(&s.outer, w)?);
    let holes = s.holes.iter().filter_map(|h| cut_contour(h, w));
    out.holes = holes.collect();
    Some(out)
}

/// The part of the line a–b, `hw` wide to each side, that touches `w` and keeps all its width in range.
fn cut_line(a: Point, b: Point, hw: Coord, w: &Window) -> Option<(Point, Point)> {
    let hw = hw.max(0);
    let (a, b) = clip_line(a - w.at, b - w.at, w.half.saturating_add(hw))?;
    clip_line(a + w.at, b + w.at, FAR.saturating_sub(hw) - GRID)
}

/// The part of the line a–b whose coordinates are at most `max`.
fn clip_line(a: Point, b: Point, max: Coord) -> Option<(Point, Point)> {
    let max = max as f64;
    let (dx, dy) = (b.x as f64 - a.x as f64, b.y as f64 - a.y as f64);
    let (mut from, mut to) = (0.0f64, 1.0f64);
    for (p, d) in [(a.x as f64, dx), (a.y as f64, dy)] {
        if d == 0.0 {
            if p.abs() > max {
                return None;
            }
            continue;
        }
        let (u, v) = ((-max - p) / d, (max - p) / d);
        (from, to) = (from.max(u.min(v)), to.min(u.max(v)));
    }
    let at = |t: f64| {
        let on = |p: Coord, d: f64| (p as f64 + t * d).round() as Coord;
        Point::new(on(a.x, dx), on(a.y, dy))
    };
    (from <= to).then(|| {
        let start = if from > 0.0 { at(from) } else { a };
        (start, if to < 1.0 { at(to) } else { b })
    })
}

/// The parts of an arc that lie in range, as angles, to the step of 1/3600 of its sweep. Not cut to the surroundings of
/// a pour: the chords an arc is computed with depend on where it starts and ends.
fn cut_arc(c: Point, radius: Coord, (start, end): (f64, f64), width: Coord) -> Vec<(f64, f64)> {
    const STEPS: u32 = 3600;
    let sweep = match tr_model::units::norm_deg(end - start) {
        0.0 => 360.0,
        s => s,
    };
    let angle = |i: u32| start + sweep * f64::from(i) / f64::from(STEPS);
    let hw = (width / 2).max(0) + GRID;
    let inside = |i: u32| {
        let (sin, cos) = angle(i).to_radians().sin_cos();
        let at = |c: Coord, u: f64| c.saturating_add((radius as f64 * u).round() as Coord);
        let q = Point::new(at(c.x, cos), at(c.y, sin));
        in_reach(Rect::new(q, q).inflate(hw))
    };
    let mut out = Vec::new();
    let mut first = None;
    for i in 0..=STEPS {
        match (first, inside(i)) {
            (None, true) => first = Some(i),
            (Some(f), false) => {
                out.push((angle(f), angle(i - 1)));
                first = None;
            }
            _ => {}
        }
    }
    out.extend(first.map(|f| (angle(f), angle(STEPS))));
    out.retain(|(a, b)| b > a);
    out
}
