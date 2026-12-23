//! Cross-check between two independent implementations of negative plane
//! layers: tr-geom (`PlaneCache`, positive copper by booleans, used by DRC /
//! connectivity) and LOUT's tr-out (`plane_image`, a polarity-switched Gerber
//! image). Both read the same tr-model board.
//!
//! [`image_copper`] evaluates a [`LayerImage`] into positive copper with
//! tr-geom booleans (dark run → union, clear run → difference, in object
//! order – the Gerber image semantics). [`compare`] reports where two copper
//! sets differ by more than a distance `eps` (one-sided Hausdorff test both
//! ways: `A \ inflate(B, eps)` and `B \ inflate(A, eps)`), so chord-tolerance
//! and 1 nm rounding differences do not count but every real disagreement
//! (missing anti-pad, spoke at another angle, wrong clearance) does.

use tr_geom::boolean::{self, area, Shapes};
use tr_geom::shape::{segments_for, BBox, Coord, Poly, Pt, Shape, UM};
use tr_out::gerber::{ApShape, LayerImage, Prim, RVert};

/// tr-out nm → tr-geom model units.
const K: Coord = tr_model::units::UNITS_PER_NM;

fn p(q: tr_out::geom::Pt) -> Pt {
    Pt::new(q.x * K, q.y * K)
}

/// Flattening tolerance for image arcs / circles.
pub const TOL: Coord = UM / 4;

/// Region vertices (arc edges from vertex i to i+1) → polygon ring.
fn ring(v: &[RVert]) -> Vec<Pt> {
    let n = v.len();
    let mut out = Vec::new();
    for i in 0..n {
        let a = p(v[i].p);
        out.push(a);
        let Some((c, ccw)) = v[i].arc else { continue };
        let b = p(v[(i + 1) % n].p);
        let c = p(c);
        let (ax, ay) = ((a.x - c.x) as f64, (a.y - c.y) as f64);
        let (bx, by) = ((b.x - c.x) as f64, (b.y - c.y) as f64);
        let r = ax.hypot(ay);
        let a0 = ay.atan2(ax);
        let mut sweep = by.atan2(bx) - a0;
        if ccw {
            while sweep <= 0.0 {
                sweep += std::f64::consts::TAU;
            }
        } else {
            while sweep >= 0.0 {
                sweep -= std::f64::consts::TAU;
            }
        }
        if a == b && sweep.abs() < 1e-12 {
            sweep = if ccw {
                std::f64::consts::TAU
            } else {
                -std::f64::consts::TAU
            };
        }
        let m = segments_for(r, TOL as f64, sweep);
        for k in 1..m {
            let t = a0 + sweep * k as f64 / m as f64;
            out.push(Pt::new(
                c.x + (r * t.cos()).round() as Coord,
                c.y + (r * t.sin()).round() as Coord,
            ));
        }
    }
    out
}

fn circle(c: Pt, d_nm: i64) -> Shapes {
    boolean::to_polys(&Shape::Circle { c, r: d_nm * K / 2 }, TOL, false)
}

/// Positive copper of one prim, or the name of an unsupported construct.
fn prim_shapes(img: &LayerImage, pr: &Prim) -> Result<Shapes, String> {
    let ap = |k: u32| img.apertures.list[k as usize].0;
    let round = |k: u32| match ap(k) {
        ApShape::Circle(d) => Ok(d * K / 2),
        s => Err(format!("stroke with aperture {s:?}")),
    };
    Ok(match pr {
        Prim::Region { pts, .. } => {
            let r = ring(pts);
            boolean::normalize(boolean::to_polys(
                &Shape::Polygon(Poly {
                    outer: r,
                    holes: vec![],
                }),
                TOL,
                false,
            ))
        }
        Prim::Flash { ap: k, at, .. } => match ap(*k) {
            ApShape::Circle(d) => circle(p(*at), d),
            ApShape::Donut { outer, inner } => {
                boolean::difference(&circle(p(*at), outer), &circle(p(*at), inner))
            }
            s => return Err(format!("flash {s:?}")),
        },
        Prim::Line { ap: k, a, b, .. } => boolean::to_polys(
            &Shape::Capsule {
                a: p(*a),
                b: p(*b),
                hw: round(*k)?,
            },
            TOL,
            false,
        ),
        Prim::Arc {
            ap: k,
            start,
            end,
            center,
            ccw,
            ..
        } => {
            let (s, e, c) = (p(*start), p(*end), p(*center));
            let (sx, sy) = ((s.x - c.x) as f64, (s.y - c.y) as f64);
            let (ex, ey) = ((e.x - c.x) as f64, (e.y - c.y) as f64);
            let a0 = sy.atan2(sx).to_degrees();
            let mut sw = ey.atan2(ex).to_degrees() - a0;
            if *ccw {
                while sw <= 0.0 {
                    sw += 360.0;
                }
            } else {
                while sw >= 0.0 {
                    sw -= 360.0;
                }
            }
            let radius = sx.hypot(sy).round() as Coord;
            boolean::to_polys(
                &Shape::Arc {
                    c,
                    radius,
                    start_deg: a0,
                    sweep_deg: sw,
                    hw: round(*k)?,
                },
                TOL,
                false,
            )
        }
        Prim::Polarity { .. } => Shapes::new(),
    })
}

/// Evaluate a layer image (polarity runs in order) into positive copper.
/// `Err` lists constructs this evaluator does not support.
pub fn image_copper(img: &LayerImage) -> Result<Shapes, String> {
    let mut acc = Shapes::new();
    let mut run: Vec<Shapes> = Vec::new();
    let mut dark = true;
    let flush = |acc: &mut Shapes, run: &mut Vec<Shapes>, dark: bool| {
        if run.is_empty() {
            return;
        }
        let u = boolean::union_all(run.iter());
        *acc = if dark {
            boolean::union(acc, &u)
        } else {
            boolean::difference(acc, &u)
        };
        run.clear();
    };
    for pr in &img.prims {
        if let Prim::Polarity { dark: d } = pr {
            flush(&mut acc, &mut run, dark);
            dark = *d;
            continue;
        }
        run.push(prim_shapes(img, pr)?);
    }
    flush(&mut acc, &mut run, dark);
    Ok(acc)
}

/// A place where the two copper sets disagree.
#[derive(Clone, Debug)]
pub struct Diff {
    /// true: copper in `a` that `b` lacks; false: the other way round.
    pub only_in_a: bool,
    pub bbox: BBox,
    /// Area of the residue piece (model units²).
    pub area: f64,
}

/// Pieces of `a \ inflate(b, eps)` and `b \ inflate(a, eps)`.
pub fn compare(a: &Shapes, b: &Shapes, eps: Coord) -> Vec<Diff> {
    let mut out = Vec::new();
    for (only_in_a, x, y) in [(true, a, b), (false, b, a)] {
        let grown = boolean::offset(y, eps, boolean::Join::Round(TOL));
        let r = boolean::difference(x, &grown);
        for s in r {
            let one: Shapes = vec![s];
            let ar = area(&one);
            if ar <= 0.0 {
                continue;
            }
            let bb = boolean::shape_bboxes(&one)[0];
            out.push(Diff {
                only_in_a,
                bbox: bb,
                area: ar,
            });
        }
    }
    out
}

/// tr-geom [`TextGeometry`](tr_geom::model::TextGeometry) provider backed by
/// LOUT's lane-local stroke font (`tr_out::font`) – the font tr-out draws
/// copper text with in Gerber / ODB++ / PDF. Plugging it into
/// `from_model_with_text` makes tr-geom's copper text (DRC, pour obstacles)
/// the same ink as the outputs (run 14). Barcode texts give their bars as
/// areas (`tr_out::barcode`, as tr-out's layer image draws them – run 24; the
/// optional human-readable line of `BarcodeParams::show_text` is not included,
/// `TextGeom` holds strokes or areas, not both); TrueType texts are drawn with
/// the stroke font, as tr-out does.
pub struct LoutFont;

/// Bars of a barcode text as tr-geom polygons (`None`: unsupported kind,
/// characters the symbology cannot encode, zero size).
fn barcode_bars(
    b: &tr_model::Board,
    t: &tr_model::Text,
    kind: &str,
) -> Option<Vec<tr_geom::shape::Poly>> {
    use tr_out::barcode::{bars, bars_sym, modules, Kind, Sym};
    use tr_out::geom::{nm, pt};
    let k = Kind::parse(kind)?;
    let s = tr_out::font::resolve(b, t);
    let q = match &t.barcode {
        None => bars(
            k,
            &s,
            pt(t.position),
            nm(t.stroke_width),
            nm(t.height),
            t.rotation,
            t.mirrored,
        )
        .ok()?,
        Some(prm) => {
            let m = modules(k, &s).ok()?;
            let n = m.iter().map(|&w| w as u32).sum();
            let sym = Sym::from_params(prm, nm(t.stroke_width), nm(t.height), n);
            bars_sym(k, &s, pt(t.position), sym, t.rotation, t.mirrored).ok()?
        }
    };
    let v: Vec<tr_geom::shape::Poly> = q
        .iter()
        .map(|r| tr_geom::shape::Poly {
            outer: r.iter().map(|x| p(*x)).collect(),
            holes: vec![],
        })
        .collect();
    (!v.is_empty()).then_some(v)
}

impl tr_geom::model::TextGeometry for LoutFont {
    fn geometry(
        &self,
        b: &tr_model::Board,
        t: &tr_model::Text,
    ) -> Option<tr_geom::model::TextGeom> {
        if let tr_model::Font::Barcode { kind } = &t.font {
            return barcode_bars(b, t, kind).map(tr_geom::model::TextGeom::Areas);
        }
        let s = tr_out::font::resolve(b, t);
        let w = tr_out::geom::nm(t.stroke_width).max(0);
        let laid = tr_out::font::layout(
            &s,
            tr_out::geom::pt(t.position),
            tr_out::geom::nm(t.height),
            w,
            t.rotation,
            t.mirrored,
        );
        if laid.strokes.is_empty() {
            return None;
        }
        let lines = laid
            .strokes
            .iter()
            .map(|l| l.iter().map(|q| p(*q)).collect())
            .collect();
        Some(tr_geom::model::TextGeom::Strokes {
            lines,
            width: w * K,
        })
    }
}
