//! The plane pair: facing copper of the two nets and the rectangle that stands for it.

use std::collections::BTreeMap;

use tr_geom::board::{GeomBoard, Kind};
use tr_geom::boolean::{self, Shapes};
use tr_geom::model::{poly_of, CONTOUR_TOL};
use tr_geom::plane::is_plane_id;
use tr_geom::shape::{BBox, Coord, Pt, Shape, UM};
use tr_model::{Board, PolygonId, StackEntry};
use tr_pdn::{CopperLayer, LayerCopper};
use tr_pdn_ac::PlanePair;

use crate::extract::Dielectric;
use crate::finding::{DielectricValue, Finding};

/// Metres per model unit (10 pm).
pub(crate) const M_PER_UNIT: f64 = 1e-11;

/// Facing areas below this are rounding (1 µm²), in model units².
const MIN_AREA: f64 = (UM * UM) as f64;

/// Copper of one net by layer.
pub(crate) type NetLayers = BTreeMap<u8, Shapes>;

pub(crate) fn metres(v: Coord) -> f64 {
    v as f64 * M_PER_UNIT
}

/// Back to the overlay grid; the polygons were on it before they became metres.
pub(crate) fn net_layers(areas: &[LayerCopper]) -> NetLayers {
    let ring = |r: &Vec<tr_pdn::Point>| {
        r.iter()
            .map(|p| {
                boolean::ip(Pt::new(
                    (p.x / M_PER_UNIT).round() as Coord,
                    (p.y / M_PER_UNIT).round() as Coord,
                ))
            })
            .collect::<Vec<_>>()
    };
    areas
        .iter()
        .filter_map(|a| {
            let shapes = a
                .polys
                .iter()
                .map(|p| {
                    std::iter::once(&p.outer)
                        .chain(&p.holes)
                        .map(ring)
                        .collect()
                })
                .collect();
            Some((u8::try_from(a.layer.0).ok()?, shapes))
        })
        .collect()
}

/// Distance between the facing surfaces of two copper layers.
pub(crate) fn gap_m(layers: &[CopperLayer], a: u8, b: u8) -> Option<f64> {
    let find = |l: u8| layers.iter().find(|c| c.index.0 == u32::from(l));
    let (upper, lower) = (find(a.min(b))?, find(a.max(b))?);
    Some(upper.z_m - upper.thickness_m / 2.0 - lower.z_m - lower.thickness_m / 2.0)
}

/// The facing copper chosen as the plane pair.
pub(crate) struct Facing {
    pub supply: u8,
    pub ret: u8,
    /// One connected piece.
    pub piece: Shapes,
    /// All other facing areas: supply layer, return layer, m².
    pub others: Vec<(u8, u8, f64)>,
    /// Σ area / separation of the others, as a fraction of the same of the piece.
    pub other_share: f64,
    /// Copper layers between the two planes.
    pub between: bool,
}

/// Finds the piece with the largest area / separation. `None`: nothing faces.
pub(crate) fn facing(
    board: &Board,
    geom: &GeomBoard,
    layers: &[CopperLayer],
    supply: &NetLayers,
    ret: &NetLayers,
) -> Option<Facing> {
    let mut shields: BTreeMap<u8, Shapes> = BTreeMap::new();
    let mut planes: Option<BTreeMap<u8, Shapes>> = None;
    let mut all = 0.0;
    let mut areas: BTreeMap<(u8, u8), f64> = BTreeMap::new();
    let mut best: Option<(f64, f64, (u8, u8), Shapes)> = None;
    for (&s, s_cu) in supply {
        for (&r, r_cu) in ret.iter().filter(|(r, _)| **r != s) {
            let Some(gap) = gap_m(layers, s, r).filter(|g| *g > 0.0) else {
                continue;
            };
            let mut both = boolean::intersection(s_cu, r_cu);
            for l in s.min(r) + 1..s.max(r) {
                if both.is_empty() {
                    break;
                }
                let shield = shields.entry(l).or_insert_with(|| {
                    let planes = planes.get_or_insert_with(|| plane_copper(board));
                    let own = [supply.get(&l), ret.get(&l), planes.get(&l)];
                    let foreign = area_copper(board, geom, l);
                    boolean::union_all(own.into_iter().flatten().chain(&foreign))
                });
                both = boolean::difference(&both, shield);
            }
            for shape in boolean::canonical(both) {
                let piece = vec![shape];
                let area = boolean::area(&piece);
                if area < MIN_AREA {
                    continue;
                }
                all += area / gap;
                *areas.entry((s, r)).or_default() += area;
                if best.as_ref().is_none_or(|b| area / gap > b.0) {
                    best = Some((area / gap, area, (s, r), piece));
                }
            }
        }
    }
    let (own, area, pair, piece) = best?;
    if let Some(a) = areas.get_mut(&pair) {
        *a -= area;
    }
    Some(Facing {
        supply: pair.0,
        ret: pair.1,
        piece,
        others: areas
            .into_iter()
            .filter(|(_, a)| *a >= MIN_AREA)
            .map(|((s, r), a)| (s, r, a * M_PER_UNIT * M_PER_UNIT))
            .collect(),
        other_share: all / own - 1.0,
        between: pair.0.abs_diff(pair.1) > 1,
    })
}

fn shapes_of(shapes: &[tr_model::Shape]) -> Vec<Shapes> {
    shapes
        .iter()
        .map(|s| boolean::to_polys(&Shape::Polygon(poly_of(s, CONTOUR_TOL)), CONTOUR_TOL, false))
        .collect()
}

/// Copper of the plane layers, whatever their net.
fn plane_copper(board: &Board) -> BTreeMap<u8, Shapes> {
    tr_geom::plane::plane_shapes(board)
        .into_iter()
        .map(|(l, _, shapes)| (l, boolean::union_all(shapes_of(&shapes).iter())))
        .collect()
}

/// Pours, fills and regions of any net on `layer`.
fn area_copper(board: &Board, geom: &GeomBoard, layer: u8) -> Vec<Shapes> {
    geom.iter()
        .filter(|o| !is_plane_id(o.id))
        .filter_map(|o| {
            let part = o.part_on(layer).filter(|p| !p.hole && !p.npth)?;
            match o.kind {
                Kind::Fill | Kind::Region => {
                    Some(vec![boolean::to_polys(&part.shape, CONTOUR_TOL, false)])
                }
                Kind::Pour => {
                    let fill = board.polygon(PolygonId(o.id))?.fill.as_ref()?;
                    Some(shapes_of(fill))
                }
                _ => None,
            }
        })
        .flatten()
        .collect()
}

/// The piece of `copper` that contains `piece`.
pub(crate) fn piece_with(copper: &Shapes, piece: &Shapes) -> Option<Shape> {
    let bb = bbox(piece)?;
    let own = copper.iter().find(|s| {
        let s = vec![s.to_vec()];
        bbox(&s).is_some_and(|b| b.intersects(&bb))
            && boolean::area(&boolean::intersection(&s, piece)) >= MIN_AREA
    })?;
    let ring = |r: &Vec<boolean::IP>| r.iter().map(|p| boolean::pt(*p)).collect::<Vec<_>>();
    let (outer, holes) = own.split_first()?;
    Some(Shape::Polygon(tr_geom::shape::Poly {
        outer: ring(outer),
        holes: holes.iter().map(ring).collect(),
    }))
}

fn bbox(s: &Shapes) -> Option<BBox> {
    boolean::shape_bboxes(s)
        .into_iter()
        .reduce(|a, b| a.union(b))
}

/// The rectangle that stands for the facing copper, and how well it does.
#[derive(Debug, Clone, PartialEq)]
pub struct PlaneFit {
    /// Copper layer of the supply plane, 0 = top.
    pub supply_layer: u8,
    /// Copper layer of the return plane.
    pub return_layer: u8,
    /// Sides of the rectangle; their product is the facing copper area.
    pub a_m: f64,
    pub b_m: f64,
    /// Distance between the facing copper surfaces.
    pub separation_m: f64,
    /// Copper thickness of each plane; for two different ones the value with the same total resistance.
    pub copper_m: f64,
    /// Conductivity from the caller's material.
    pub sigma_s_per_m: f64,
    /// `None` when the stack-up does not state it, see [`Finding::MissingDielectric`].
    pub eps_r: Option<f64>,
    /// `None` when the stack-up does not state it.
    pub loss_tangent: Option<f64>,
    /// Area error of the rectangle: the fraction of the copper that lies outside it when both have the same centre
    /// (as much of the rectangle has no copper).
    pub mismatch: f64,
    /// Lower left corner of the facing copper on the board, in metres.
    pub origin_m: (f64, f64),
    /// Side of the rectangle / side of the bounding box of the copper.
    pub scale: f64,
}

impl PlaneFit {
    /// The plane pair for the impedance calculation; `None` while a dielectric value is missing.
    pub fn pair(&self) -> Option<PlanePair> {
        Some(PlanePair {
            a_m: self.a_m,
            b_m: self.b_m,
            separation_m: self.separation_m,
            eps_r: self.eps_r?,
            loss_tangent: self.loss_tangent?,
            copper_m: self.copper_m,
            sigma_s_per_m: self.sigma_s_per_m,
        })
    }

    /// A place on the board (metres) in the coordinates of the rectangle.
    pub fn to_plane(&self, x_m: f64, y_m: f64) -> (f64, f64) {
        (
            (x_m - self.origin_m.0) * self.scale,
            (y_m - self.origin_m.1) * self.scale,
        )
    }
}

/// Fits the rectangle and collects the stack-up values. `None` only for a piece without extent.
pub(crate) fn fit(
    board: &Board,
    layers: &[CopperLayer],
    f: &Facing,
    sigma: f64,
    stated: &Dielectric,
    findings: &mut Vec<Finding>,
) -> Option<PlaneFit> {
    let bb = bbox(&f.piece)?;
    let (w, h) = ((bb.max.x - bb.min.x) as f64, (bb.max.y - bb.min.y) as f64);
    let area = boolean::area(&f.piece);
    if !(w > 0.0 && h > 0.0 && area > 0.0) {
        return None;
    }
    let scale = (area / (w * h)).sqrt();
    let inset = |side: f64| (side * (1.0 - scale) / 2.0).round() as Coord;
    let (dx, dy) = (inset(w), inset(h));
    let corner = |x, y| boolean::ip(Pt::new(x, y));
    let rect: Shapes = vec![vec![vec![
        corner(bb.min.x + dx, bb.min.y + dy),
        corner(bb.max.x - dx, bb.min.y + dy),
        corner(bb.max.x - dx, bb.max.y - dy),
        corner(bb.min.x + dx, bb.max.y - dy),
    ]]];
    let outside = boolean::area(&boolean::difference(&f.piece, &rect));
    let thickness = |l: u8| {
        layers
            .iter()
            .find(|c| c.index.0 == u32::from(l))
            .map(|c| c.thickness_m)
    };
    let (ts, tr) = (thickness(f.supply)?, thickness(f.ret)?);
    let (eps_r, loss_tangent) = dielectric(board, f.supply, f.ret, stated, findings);
    Some(PlaneFit {
        supply_layer: f.supply,
        return_layer: f.ret,
        a_m: w * scale * M_PER_UNIT,
        b_m: h * scale * M_PER_UNIT,
        separation_m: gap_m(layers, f.supply, f.ret)?,
        copper_m: if ts == tr {
            ts
        } else {
            2.0 * ts * tr / (ts + tr)
        },
        sigma_s_per_m: sigma,
        eps_r,
        loss_tangent,
        mismatch: outside / area,
        origin_m: (metres(bb.min.x), metres(bb.min.y)),
        scale,
    })
}

/// Permittivity and loss tangent between two copper layers. Several dielectrics are capacitors in series:
/// d/ε = Σ dᵢ/εᵢ, and each loss tangent weighs with its share of the voltage.
fn dielectric(
    board: &Board,
    a: u8,
    b: u8,
    stated: &Dielectric,
    findings: &mut Vec<Finding>,
) -> (Option<f64>, Option<f64>) {
    let (upper, lower) = (a.min(b), a.max(b));
    let mut inside = false;
    // Σ d, Σ d/ε, Σ d·tan δ/ε
    let (mut d_sum, mut d_eps, mut d_tan) = (0.0, Some(0.0), Some(0.0));
    for e in &board.stackup().entries {
        match e {
            StackEntry::Copper { index, .. } => inside = (upper..lower).contains(index),
            StackEntry::Dielectric {
                name,
                thickness,
                dk,
                df,
                ..
            } if inside && *thickness > 0 => {
                let d = metres(*thickness);
                // a reader stores 1 and 0 for values the file does not have
                let eps = stated
                    .eps_r
                    .or((dk.is_finite() && *dk > 1.0).then_some(*dk));
                let tan = stated
                    .loss_tangent
                    .or((df.is_finite() && *df > 0.0).then_some(*df));
                for (missing, value) in [
                    (eps.is_none(), DielectricValue::Permittivity),
                    (tan.is_none(), DielectricValue::LossTangent),
                ] {
                    if missing {
                        findings.push(Finding::MissingDielectric {
                            layer: name.clone(),
                            value,
                        });
                    }
                }
                d_sum += d;
                d_eps = d_eps.zip(eps).map(|(sum, eps)| sum + d / eps);
                d_tan = d_tan
                    .zip(eps.zip(tan))
                    .map(|(sum, (eps, tan))| sum + d / eps * tan);
            }
            StackEntry::Dielectric { .. } => {}
        }
    }
    let weight = d_eps.filter(|w| *w > 0.0);
    (
        weight.map(|w| d_sum / w),
        // different loss tangents cannot be combined without the permittivities
        stated
            .loss_tangent
            .or(d_tan.zip(weight).map(|(t, w)| t / w)),
    )
}
