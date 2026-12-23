//! Copper of one net per layer, in model units: union of all copper objects, cut at the board edge, minus drilled
//! holes.
//!
//! Polygons use the integer overlay of `tr_geom::boolean` (1 nm grid), so the same board gives the same polygons.

use tr_geom::board::{GeomBoard, Kind, Obj};
use tr_geom::boolean::{self, Shapes};
use tr_geom::dist::{core_dist_below, core_of, Core};
use tr_geom::holes::Drill;
use tr_geom::model::{poly_of, ring_of, CONTOUR_TOL};
use tr_geom::plane::is_plane_id;
use tr_geom::shape::{segments_for, BBox, Coord, Corner, Poly, Pt, Shape, NM, UM};
use tr_model::{Board, Contour, NetId, PolygonId};

/// A curve of radius `r` becomes chords with an error of `r / CHORD_DIV`: a full turn loses 4/3 of that ratio, i.e.
/// 0.09 % of its area, below the 0.1 % the extraction promises.
const CHORD_DIV: Coord = 1500;

/// Largest chord error of any curve.
const MAX_CHORD: Coord = UM;

/// Fewest corners of a circle.
const MIN_CORNERS: usize = 32;

/// Copper lying outside the board that is smaller than this is rounding, not a finding (1 µm²).
const MIN_CUT_AREA: f64 = (UM * UM) as f64;

fn chord_tol(r: Coord) -> Coord {
    (r / CHORD_DIV).clamp(NM, MAX_CHORD)
}

/// Regular polygon with exactly the area of the circle. Lands and drills are most of the vertices of a net, so they get
/// few corners: at least [`MIN_CORNERS`] (outline within 0.33 % of the radius), more where that is over [`MAX_CHORD`].
fn circle(c: Pt, r: Coord) -> Shapes {
    if r <= 0 {
        return Vec::new();
    }
    let tau = std::f64::consts::TAU;
    let n = segments_for(r as f64, MAX_CHORD as f64, tau).max(MIN_CORNERS);
    let step = tau / n as f64;
    let rr = r as f64 * (step / step.sin()).sqrt();
    let ring = (0..n).map(|i| {
        let (s, co) = (step * i as f64).sin_cos();
        let (x, y) = ((rr * co).round() as Coord, (rr * s).round() as Coord);
        boolean::ip(Pt::new(c.x + x, c.y + y))
    });
    vec![vec![ring.collect()]]
}

/// Polygons of one shape with the area error bound of [`CHORD_DIV`].
pub(crate) fn polygons(s: &Shape) -> Shapes {
    if let Shape::Circle { c, r } = s {
        return circle(*c, *r);
    }
    let r = match s {
        Shape::Capsule { hw, .. } | Shape::Arc { hw, .. } => *hw,
        Shape::Rect {
            corner: Corner::Round(r),
            ..
        } => *r,
        _ => 0,
    };
    boolean::to_polys(s, chord_tol(r), false)
}

fn rings_of(p: &Poly) -> Shapes {
    let ring = |r: &Vec<Pt>| r.iter().map(|q| boolean::ip(*q)).collect::<Vec<_>>();
    let mut rings = vec![ring(&p.outer)];
    rings.extend(p.holes.iter().map(ring));
    boolean::normalize(vec![rings])
}

/// Polygons of the copper of `o` on `layer`; `None` where the object has only a drill or nothing there.
fn object_polygons(b: &Board, o: &Obj, layer: u8) -> Option<Shapes> {
    let part = o.part_on(layer)?;
    if part.hole || part.npth {
        return None;
    }
    if o.kind == Kind::Pour && !is_plane_id(o.id) {
        // the pieces of a stored fill one by one: as one even-odd area two overlapping pieces would cancel out
        let fill = b.polygon(PolygonId(o.id))?.fill.as_ref()?;
        let pieces: Vec<Shapes> = fill
            .iter()
            .map(|s| rings_of(&poly_of(s, CONTOUR_TOL)))
            .collect();
        return Some(boolean::union_all(pieces.iter()));
    }
    Some(polygons(&part.shape))
}

/// The board area (outline minus cut-outs); `None` when the board has no outline.
pub(crate) fn board_area(b: &Board) -> Option<Shapes> {
    let ring = |c: &Contour| Poly {
        outer: ring_of(c, CONTOUR_TOL),
        holes: vec![],
    };
    if b.outline().len() < 2 {
        return None;
    }
    let area = rings_of(&ring(b.outline()));
    let cuts: Vec<Shapes> = b
        .board_cutouts()
        .filter(|(_, c)| c.len() >= 2)
        .map(|(_, c)| rings_of(&ring(c)))
        .collect();
    Some(if cuts.is_empty() {
        area
    } else {
        boolean::difference(&area, &boolean::union_all(cuts.iter()))
    })
}

/// Copper of one net on one layer.
pub(crate) struct LayerCopper {
    /// Disjoint pieces, each connected; holes of the drills are cut out.
    pub pieces: Shapes,
    /// Copper removed because it lies outside the board, model units².
    pub off_board: f64,
}

/// Unites the copper of `net` on `layer`. `plane` = the layer's computed plane copper when it is a plane of this net.
pub(crate) fn layer_copper(
    b: &Board,
    objs: &[&Obj],
    layer: u8,
    plane: Option<&[tr_model::Shape]>,
    area: Option<&Shapes>,
    drills: &[Drill],
) -> LayerCopper {
    let mut parts: Vec<Shapes> = objs
        .iter()
        .filter_map(|o| object_polygons(b, o, layer))
        .collect();
    for s in plane.unwrap_or_default() {
        parts.push(rings_of(&poly_of(s, CONTOUR_TOL)));
    }
    let mut cu = boolean::union_all(parts.iter());
    let mut off_board = 0.0;
    if let (Some(area), false) = (area, cu.is_empty()) {
        let out = boolean::area(&boolean::difference(&cu, area));
        if out > MIN_CUT_AREA {
            off_board = out;
            cu = boolean::intersection(&cu, area);
        }
    }
    let cu = drilled(cu, layer, drills);
    LayerCopper {
        pieces: boolean::canonical(cu),
        off_board,
    }
}

/// `cu` minus the drills passing through `layer`.
fn drilled(cu: Shapes, layer: u8, drills: &[Drill]) -> Shapes {
    let Some(bb) = bbox(&cu) else { return cu };
    let holes: Vec<Shapes> = drills
        .iter()
        .filter(|d| d.from <= layer && layer <= d.to && d.shape.bbox().intersects(&bb))
        .map(|d| polygons(&d.shape))
        .collect();
    if holes.is_empty() {
        return cu;
    }
    boolean::difference(&cu, &boolean::union_all(holes.iter()))
}

/// The part of a pad's lands that is left on `layer` after cutting (`area`, only where the layer's copper crosses the
/// board edge) and drilling. The lands are part of the net's copper, so this equals lands ∩ copper without running
/// the overlay on the whole layer for every pad.
pub(crate) fn contact(
    lands: &[Shapes],
    layer: u8,
    area: Option<&Shapes>,
    drills: &[Drill],
) -> Shapes {
    let mut cu = boolean::union_all(lands.iter());
    if let Some(area) = area {
        cu = boolean::intersection(&cu, area);
    }
    boolean::canonical(drilled(cu, layer, drills))
}

fn bbox(s: &Shapes) -> Option<BBox> {
    boolean::shape_bboxes(s)
        .into_iter()
        .reduce(|a, b| a.union(b))
}

/// Outer ring and holes of one overlay shape in model units.
pub(crate) fn poly_of_rings(shape: &[Vec<boolean::IP>]) -> Option<Poly> {
    let ring = |r: &Vec<boolean::IP>| r.iter().map(|p| boolean::pt(*p)).collect::<Vec<_>>();
    let (outer, holes) = shape.split_first()?;
    Some(Poly {
        outer: ring(outer),
        holes: holes.iter().map(ring).collect(),
    })
}

/// A piece of copper prepared for distance queries.
pub(crate) struct Piece {
    pub layer: u8,
    pub poly: Poly,
    pub bb: BBox,
    pub core: Core,
}

impl Piece {
    pub fn new(layer: u8, poly: Poly) -> Piece {
        let s = Shape::Polygon(poly);
        let core = core_of(&s, CONTOUR_TOL);
        let bb = s.bbox();
        let Shape::Polygon(poly) = s else {
            unreachable!("built as a polygon two lines above")
        };
        Piece {
            layer,
            poly,
            bb,
            core,
        }
    }

    /// Copper of the piece is at most `gap` away from `other`.
    pub fn within(&self, other: &Core, other_bb: &BBox, gap: Coord) -> bool {
        self.bb.intersects(&other_bb.inflate(gap))
            && core_dist_below(
                &self.core,
                other,
                (other.r + self.core.r + gap as f64).next_up(),
            )
            .is_some()
    }

    /// Area in model units².
    pub fn area(&self) -> f64 {
        ring_area(&self.poly.outer).abs()
            - self
                .poly
                .holes
                .iter()
                .map(|h| ring_area(h).abs())
                .sum::<f64>()
    }
}

fn ring_area(r: &[Pt]) -> f64 {
    let twice: i128 = (0..r.len())
        .map(|i| tr_model::units::cross(r[i], r[(i + 1) % r.len()]))
        .sum();
    twice as f64 / 2.0
}

/// Copper objects of `net` in the geometry board, ordered by id; computed plane pieces are left out.
pub(crate) fn objects_of(g: &GeomBoard, net: NetId) -> Vec<&Obj> {
    let mut v: Vec<&Obj> = g
        .iter()
        .filter(|o| o.net == Some(net) && !is_plane_id(o.id))
        .collect();
    v.sort_by_key(|o| o.id);
    v
}
