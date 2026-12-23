//! Silkscreen clipped at the solder-mask openings (run 22, DESIGN §6f).
//!
//! Ink printed on an exposed pad does not stick (or contaminates the solder joint), so board houses remove legend
//! ink from mask openings in CAM, and CAD tools offer it as an output option. [`clip_silk_to_mask`] does it on the
//! finished layer images: the mask image of the same side is turned into polygons (flashes by their aperture,
//! strokes as swept apertures, regions, clear-polarity runs subtracted), united and grown by the clearance
//! (`i_overlay` outline offset, round joins); every silk object that really overlaps the grown openings is replaced
//! by regions of *object minus openings* (holes joined by cut-ins). Objects that do not overlap stay exactly as they
//! were, so a board without silk on pads gives the same bytes as without the option.
//!
//! Opt-in ([`ClipOptions`] via [`crate::fabrication_set_with`]); the default output keeps the silk as designed –
//! RefEDA does not clip silk at mask openings unless asked, and the byte comparison with the reference needs that.
//! Strokes with a non-convex aperture (outline macro, donut) cannot be swept exactly here; they are kept unclipped
//! and reported.
//!
//! Flattening: circles and arcs become chords with ≤ [`TOL`] sag – vertices on the true curve, so the clipped ink
//! lies inside the original ink and the removed band is at most `TOL` (1 µm) narrower than the exact one.

use i_overlay::core::fill_rule::FillRule;
use i_overlay::core::overlay_rule::OverlayRule;
use i_overlay::float::simplify::SimplifyShape;
use i_overlay::float::single::SingleFloatOverlay;

use crate::cutin::cut_in;
use crate::geom::{Nm, Pt};
use crate::gerber::{ApShape, ApertureTable, LayerImage, Prim, RVert};

/// Chord sag of flattened circles and arcs, nm.
pub const TOL: f64 = 1000.0;

/// Options of the silk clip.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ClipOptions {
    /// Distance kept between ink and every mask opening, nm (≥ 0; negative is treated as 0).
    pub clearance: Nm,
}

impl ClipOptions {
    /// A clearance given in tr-model units ([`tr_model::units`], 100 per nm), e.g. `ClipOptions::from_coord(mm(0.1))`.
    /// `ClipOptions { clearance }` itself is in nm – passing an tr-model `Coord` there gives a clearance 100× too
    /// large (run 24: the IPC-2581 / ODB++ clip tests of run 23 did that and clipped with 10 mm).
    pub fn from_coord(c: tr_model::Coord) -> ClipOptions {
        ClipOptions {
            clearance: crate::geom::nm(c),
        }
    }
    /// The clearance of the board's silk-to-solder-mask rule ([`rule_clearance`]), or `None` without such a rule.
    pub fn from_board(board: &tr_model::Board) -> Option<ClipOptions> {
        rule_clearance(board).map(|clearance| ClipOptions { clearance })
    }
}

/// Gap (nm) of the highest-priority enabled `SilkToSolderMask` rule that applies to every object (scopes resolved
/// for an object without net / class / layer; rules scoped to particular objects are not applied per object here –
/// the clip uses one clearance for the whole layer).
pub fn rule_clearance(board: &tr_model::Board) -> Option<Nm> {
    let ctx = tr_model::rules::ObjCtx::default();
    board
        .rule_for_kind(
            |k| matches!(k, tr_model::RuleKind::SilkToSolderMask { .. }),
            (&ctx, None),
            None,
        )
        .and_then(|r| match r.kind {
            tr_model::RuleKind::SilkToSolderMask { gap } => Some(crate::geom::nm(gap).max(0)),
            _ => None,
        })
}

/// What the clip did to one silk image.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ClipReport {
    /// Silk objects cut (replaced by one or more regions).
    pub clipped: usize,
    /// Silk objects that lay wholly inside an opening (removed).
    pub removed: usize,
    /// Silk strokes kept unclipped because their aperture cannot be swept (non-convex).
    pub unsupported: usize,
}

impl ClipReport {
    /// `OutFile::skipped` / layer-image notes for this report (the cut is intended, the counts are information).
    pub fn notes(&self) -> Vec<(&'static str, usize)> {
        let mut v = Vec::new();
        if self.clipped > 0 {
            v.push(("silk objects clipped at solder-mask openings", self.clipped));
        }
        if self.removed > 0 {
            v.push((
                "silk objects removed (wholly inside a solder-mask opening)",
                self.removed,
            ));
        }
        if self.unsupported > 0 {
            v.push((
                "silk strokes not clipped (non-convex aperture)",
                self.unsupported,
            ));
        }
        v
    }
}

type P = [f64; 2];
type Contour = Vec<P>;
/// Outer contour first, holes after (i_overlay convention).
type Shape = Vec<Contour>;

fn segs(r: f64, sweep: f64) -> usize {
    if r <= TOL {
        return 4;
    }
    let step = 2.0 * (1.0 - TOL / r).clamp(-1.0, 1.0).acos();
    ((sweep.abs() / step).ceil() as usize).max(if sweep.abs() >= std::f64::consts::TAU - 1e-12 {
        8
    } else {
        1
    })
}

fn circle(c: P, r: f64) -> Contour {
    let n = segs(r, std::f64::consts::TAU);
    (0..n)
        .map(|k| {
            let t = std::f64::consts::TAU * k as f64 / n as f64;
            [c[0] + r * t.cos(), c[1] + r * t.sin()]
        })
        .collect()
}

/// Points of an arc from angle `a0` sweeping `sw` (signed) at radius `r`, both ends included.
fn arc_pts(c: P, r: f64, a0: f64, sw: f64, out: &mut Contour) {
    let n = segs(r, sw);
    for k in 0..=n {
        let t = a0 + sw * k as f64 / n as f64;
        out.push([c[0] + r * t.cos(), c[1] + r * t.sin()]);
    }
}

/// Stadium around segment a–b with radius r (counter-clockwise).
fn capsule(a: P, b: P, r: f64) -> Contour {
    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
    if dx == 0.0 && dy == 0.0 {
        return circle(a, r);
    }
    let th = dy.atan2(dx);
    let h = std::f64::consts::FRAC_PI_2;
    let mut v = Vec::new();
    arc_pts(b, r, th - h, std::f64::consts::PI, &mut v);
    arc_pts(a, r, th + h, std::f64::consts::PI, &mut v);
    v
}

fn area2(c: &[P]) -> f64 {
    let n = c.len();
    (0..n)
        .map(|i| {
            let (a, b) = (c[i], c[(i + 1) % n]);
            a[0] * b[1] - b[0] * a[1]
        })
        .sum()
}

fn shapes_area(s: &[Shape]) -> f64 {
    s.iter()
        .flat_map(|sh| sh.iter())
        .map(|c| area2(c) / 2.0)
        .sum::<f64>()
}

fn ccw(mut c: Contour, outer: bool) -> Contour {
    if (area2(&c) > 0.0) != outer {
        c.reverse();
    }
    c
}

/// Convex hull (Andrew's monotone chain), counter-clockwise.
fn hull(mut p: Vec<P>) -> Contour {
    p.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    p.dedup();
    if p.len() < 3 {
        return p;
    }
    let cross = |o: P, a: P, b: P| (a[0] - o[0]) * (b[1] - o[1]) - (a[1] - o[1]) * (b[0] - o[0]);
    let mut h: Vec<P> = Vec::with_capacity(2 * p.len());
    for pass in 0..2 {
        let start = h.len();
        let it: Box<dyn Iterator<Item = &P>> = if pass == 0 {
            Box::new(p.iter())
        } else {
            Box::new(p.iter().rev())
        };
        for &q in it {
            while h.len() >= start + 2 && cross(h[h.len() - 2], h[h.len() - 1], q) <= 0.0 {
                h.pop();
            }
            h.push(q);
        }
        h.pop();
    }
    h
}

fn rot(x: f64, y: f64, mdeg: i32) -> P {
    let t = (mdeg as f64 / 1000.0).to_radians();
    [x * t.cos() - y * t.sin(), x * t.sin() + y * t.cos()]
}

fn rounded_box(hw: f64, hh: f64, r: f64, mdeg: i32) -> Contour {
    let r = r.clamp(0.0, hw.min(hh));
    let mut v = Vec::new();
    let h = std::f64::consts::FRAC_PI_2;
    for (k, (sx, sy)) in [(1.0, 1.0), (-1.0, 1.0), (-1.0, -1.0), (1.0, -1.0)]
        .iter()
        .enumerate()
    {
        let c = [sx * (hw - r), sy * (hh - r)];
        if r > 0.0 {
            arc_pts(c, r, h * k as f64, h, &mut v);
        } else {
            v.push(c);
        }
    }
    v.dedup();
    v.into_iter().map(|p| rot(p[0], p[1], mdeg)).collect()
}

/// Aperture shape at the origin as polygons (outer + holes); `None` for an unknown outline index.
fn aperture_shape(t: &ApertureTable, s: ApShape) -> Option<Shape> {
    aperture_grown(t, s, 0.0)
}

/// Aperture shape grown by `g` ≥ 0 (Minkowski sum with a disk: exact for the convex standard shapes – sides move
/// out, corners become arcs of radius `r + g`). Donut and outline apertures only for `g == 0`.
fn aperture_grown(t: &ApertureTable, s: ApShape, g: f64) -> Option<Shape> {
    let f = |n: Nm| n as f64;
    if g > 0.0 && !convex(s) {
        return None;
    }
    Some(match s {
        ApShape::Circle(d) => vec![circle([0.0, 0.0], f(d) / 2.0 + g)],
        ApShape::Donut { outer, inner } => {
            vec![
                circle([0.0, 0.0], f(outer) / 2.0),
                ccw(circle([0.0, 0.0], f(inner) / 2.0), false),
            ]
        }
        ApShape::Rect(w, h) => vec![rounded_box(f(w) / 2.0 + g, f(h) / 2.0 + g, g, 0)],
        ApShape::RotRect { w, h, rot } => vec![rounded_box(f(w) / 2.0 + g, f(h) / 2.0 + g, g, rot)],
        ApShape::Obround(w, h) => {
            vec![rounded_box(
                f(w) / 2.0 + g,
                f(h) / 2.0 + g,
                f(w.min(h)) / 2.0 + g,
                0,
            )]
        }
        ApShape::RotObround { w, h, rot } => {
            vec![rounded_box(
                f(w) / 2.0 + g,
                f(h) / 2.0 + g,
                f(w.min(h)) / 2.0 + g,
                rot,
            )]
        }
        ApShape::RoundRect { w, h, r, rot } => {
            vec![rounded_box(f(w) / 2.0 + g, f(h) / 2.0 + g, f(r) + g, rot)]
        }
        ApShape::Outline(k) => {
            let cs = t.outlines.get(k as usize)?;
            cs.iter()
                .enumerate()
                .map(|(i, c)| ccw(c.iter().map(|p| [p.x as f64, p.y as f64]).collect(), i == 0))
                .collect()
        }
    })
}

fn convex(s: ApShape) -> bool {
    !matches!(s, ApShape::Outline(_) | ApShape::Donut { .. })
}

fn shift(s: &Shape, d: Pt) -> Shape {
    s.iter()
        .map(|c| {
            c.iter()
                .map(|p| [p[0] + d.x as f64, p[1] + d.y as f64])
                .collect()
        })
        .collect()
}

fn fp(p: Pt) -> P {
    [p.x as f64, p.y as f64]
}

/// Centre-line points of an arc prim (start and end included; a full circle when start == end).
fn arc_line(start: Pt, end: Pt, center: Pt, is_ccw: bool) -> Contour {
    let c = fp(center);
    let (s, e) = (fp(start), fp(end));
    let r = (s[0] - c[0]).hypot(s[1] - c[1]);
    let a0 = (s[1] - c[1]).atan2(s[0] - c[0]);
    let a1 = (e[1] - c[1]).atan2(e[0] - c[0]);
    let tau = std::f64::consts::TAU;
    let mut sw = if is_ccw {
        (a1 - a0).rem_euclid(tau)
    } else {
        -(a0 - a1).rem_euclid(tau)
    };
    if start == end || sw == 0.0 {
        sw = if is_ccw { tau } else { -tau };
    }
    let n = segs(r, sw);
    (0..=n)
        .map(|k| {
            let t = a0 + sw * k as f64 / n as f64;
            [c[0] + r * t.cos(), c[1] + r * t.sin()]
        })
        .collect()
}

/// Area swept by a disk of radius `w` along an arc: one contour (outer arc, end cap, inner arc, start cap) or an
/// annulus for a full circle when the arc radius exceeds `w`; otherwise (the stroke covers the centre) the union of
/// capsules along the centre line flattened at the arc radius (the sweep of a polyline within `TOL` of the arc is
/// within `TOL` of the true sweep, whatever `w`).
fn arc_sweep(start: Pt, end: Pt, center: Pt, is_ccw: bool, w: f64) -> Vec<Shape> {
    let c = fp(center);
    let (s, e) = (fp(start), fp(end));
    let r = (s[0] - c[0]).hypot(s[1] - c[1]);
    let tau = std::f64::consts::TAU;
    let a0 = (s[1] - c[1]).atan2(s[0] - c[0]);
    let a1 = (e[1] - c[1]).atan2(e[0] - c[0]);
    let mut sw = if is_ccw {
        (a1 - a0).rem_euclid(tau)
    } else {
        -(a0 - a1).rem_euclid(tau)
    };
    let full = start == end || sw == 0.0;
    if full {
        sw = if is_ccw { tau } else { -tau };
    }
    if r > w + TOL {
        if full {
            return vec![vec![circle(c, r + w), ccw(circle(c, r - w), false)]];
        }
        let mut v = Vec::new();
        let sg = sw.signum();
        arc_pts(c, r + w, a0, sw, &mut v);
        // end cap: from the outer side round the end point to the inner side, bulging forwards
        arc_pts(fp(end), w, a0 + sw, sg * std::f64::consts::PI, &mut v);
        arc_pts(c, r - w, a0 + sw, -sw, &mut v);
        arc_pts(
            fp(start),
            w,
            a0 + sg * std::f64::consts::PI,
            sg * std::f64::consts::PI,
            &mut v,
        );
        v.dedup();
        // a sweep of nearly 360° makes the caps overlap: the non-zero union repairs that
        return union(vec![ccw(v, true)]);
    }
    let line = arc_line(start, end, center, is_ccw);
    union(line.windows(2).map(|q| capsule(q[0], q[1], w)).collect())
}

fn rverts_contour(v: &[RVert]) -> Contour {
    let mut out = Vec::new();
    let n = v.len();
    for i in 0..n {
        let a = v[i];
        let b = v[(i + 1) % n];
        match a.arc {
            None => out.push(fp(a.p)),
            Some((c, is_ccw)) => {
                let mut pts = arc_line(a.p, b.p, c, is_ccw);
                pts.pop(); // the next vertex adds the end
                out.extend(pts);
            }
        }
    }
    out.dedup();
    out
}

enum Geo {
    Shapes(Vec<Shape>),
    Unsupported,
    Nothing,
}

/// Ink of one primitive as polygons (subject paths; non-zero fill unites overlapping pieces), grown by `g` ≥ 0 nm.
/// The second value is `true` when the growth is already applied (analytic), `false` when the caller still has to
/// offset the polygons (regions, flashes of outline / donut apertures; only for `g > 0`).
fn prim_geo_grown(t: &ApertureTable, p: &Prim, g: f64) -> (Geo, bool) {
    let ap = |a: u32| t.list.get(a as usize).map(|x| x.0);
    match p {
        Prim::Flash { ap: a, at, .. } => match ap(*a) {
            Some(s) => match aperture_grown(t, s, g) {
                Some(sh) => (Geo::Shapes(vec![shift(&sh, *at)]), true),
                None => match aperture_shape(t, s) {
                    Some(sh) => (Geo::Shapes(vec![shift(&sh, *at)]), g == 0.0),
                    None => (Geo::Unsupported, true),
                },
            },
            None => (Geo::Unsupported, true),
        },
        Prim::Line {
            ap: a,
            a: pa,
            b: pb,
            ..
        } => match ap(*a) {
            Some(ApShape::Circle(d)) => (
                Geo::Shapes(vec![vec![capsule(fp(*pa), fp(*pb), d as f64 / 2.0 + g)]]),
                true,
            ),
            Some(s) if convex(s) => {
                let Some(sh) = aperture_grown(t, s, g) else {
                    return (Geo::Unsupported, true);
                };
                let mut pts: Vec<P> = shift(&sh, *pa).remove(0);
                pts.extend(shift(&sh, *pb).remove(0));
                (Geo::Shapes(vec![vec![hull(pts)]]), true)
            }
            _ => (Geo::Unsupported, true),
        },
        Prim::Arc {
            ap: a,
            start,
            end,
            center,
            ccw: is_ccw,
            ..
        } => match ap(*a) {
            Some(ApShape::Circle(d)) => {
                let r = d as f64 / 2.0 + g;
                (
                    Geo::Shapes(arc_sweep(*start, *end, *center, *is_ccw, r)),
                    true,
                )
            }
            _ => (Geo::Unsupported, true),
        },
        Prim::Region { pts, .. } => {
            let c = rverts_contour(pts);
            if c.len() < 3 {
                (Geo::Nothing, true)
            } else {
                (Geo::Shapes(vec![vec![c]]), g == 0.0)
            }
        }
        Prim::Polarity { .. } => (Geo::Nothing, true),
    }
}

fn prim_geo(t: &ApertureTable, p: &Prim) -> Geo {
    prim_geo_grown(t, p, 0.0).0
}

fn union(paths: Vec<Contour>) -> Vec<Shape> {
    if paths.is_empty() {
        return Vec::new();
    }
    paths.simplify_shape(FillRule::NonZero)
}

/// Subject contours of a shape list with the orientation non-zero union expects (outer ccw, holes cw).
fn oriented(shapes: Vec<Shape>) -> Vec<Contour> {
    shapes
        .into_iter()
        .flat_map(|sh| sh.into_iter().enumerate().map(|(i, c)| ccw(c, i == 0)))
        .filter(|c| c.len() >= 3)
        .collect()
}

fn grow(shapes: Vec<Shape>, clearance: Nm) -> Vec<Shape> {
    if clearance <= 0 || shapes.is_empty() {
        return shapes;
    }
    use i_overlay::mesh::float::outline::offset::OutlineOffset;
    use i_overlay::mesh::float::style::{LineJoin, OutlineStyle};
    let r = clearance as f64;
    let step = 2.0 * (2.0 * TOL / r).sqrt().min(0.5);
    let style = OutlineStyle::new(r).line_join(LineJoin::Round(step));
    shapes.outline_as::<i64>(&style)
}

/// Mask openings of `mask`, grown by `clearance` nm: one entry per mask object (overlapping entries are fine – the
/// clip uses the non-zero rule), or the united openings when the mask image has clear-polarity runs (then the
/// order matters and the image is evaluated object by object).
pub fn mask_openings(mask: &LayerImage, clearance: Nm) -> Vec<Vec<Vec<[f64; 2]>>> {
    let has_clear = mask
        .prims
        .iter()
        .any(|p| matches!(p, Prim::Polarity { dark: false }));
    if !has_clear {
        let mut out = Vec::new();
        let g = clearance.max(0) as f64;
        for p in &mask.prims {
            match prim_geo_grown(&mask.apertures, p, g) {
                (Geo::Shapes(s), true) => out.extend(s),
                // regions / non-convex flashes: united first so the offset sees one outline
                (Geo::Shapes(s), false) => out.extend(grow(union(oriented(s)), clearance)),
                _ => {}
            }
        }
        return out;
    }
    let mut acc: Vec<Shape> = Vec::new();
    let mut run: Vec<Contour> = Vec::new();
    let mut dark = true;
    let flush = |acc: &mut Vec<Shape>, run: &mut Vec<Contour>, dark: bool| {
        if run.is_empty() {
            return;
        }
        let r = std::mem::take(run);
        let cur = oriented(std::mem::take(acc));
        *acc = if dark {
            let mut all = cur;
            all.extend(r);
            union(all)
        } else if cur.is_empty() {
            Vec::new()
        } else {
            cur.overlay(&r, OverlayRule::Difference, FillRule::NonZero)
        };
    };
    for p in &mask.prims {
        if let Prim::Polarity { dark: d } = p {
            flush(&mut acc, &mut run, dark);
            dark = *d;
            continue;
        }
        if let Geo::Shapes(s) = prim_geo(&mask.apertures, p) {
            run.extend(oriented(s));
        }
    }
    flush(&mut acc, &mut run, dark);
    grow(acc, clearance)
}

fn bbox(cs: &[Contour]) -> [f64; 4] {
    let mut b = [f64::MAX, f64::MAX, f64::MIN, f64::MIN];
    for p in cs.iter().flatten() {
        b[0] = b[0].min(p[0]);
        b[1] = b[1].min(p[1]);
        b[2] = b[2].max(p[0]);
        b[3] = b[3].max(p[1]);
    }
    b
}

fn seg_cross(a: P, b: P, c: P, d: P) -> bool {
    let o = |p: P, q: P, r: P| (q[0] - p[0]) * (r[1] - p[1]) - (q[1] - p[1]) * (r[0] - p[0]);
    let (d1, d2, d3, d4) = (o(c, d, a), o(c, d, b), o(a, b, c), o(a, b, d));
    if ((d1 > 0.0 && d2 < 0.0) || (d1 < 0.0 && d2 > 0.0))
        && ((d3 > 0.0 && d4 < 0.0) || (d3 < 0.0 && d4 > 0.0))
    {
        return true;
    }
    let on = |p: P, q: P, r: P, v: f64| {
        v == 0.0
            && r[0] >= p[0].min(q[0])
            && r[0] <= p[0].max(q[0])
            && r[1] >= p[1].min(q[1])
            && r[1] <= p[1].max(q[1])
    };
    on(c, d, a, d1) || on(c, d, b, d2) || on(a, b, c, d3) || on(a, b, d, d4)
}

fn inside(c: &[P], q: P) -> bool {
    let mut w = false;
    let n = c.len();
    for i in 0..n {
        let (a, b) = (c[i], c[(i + 1) % n]);
        if (a[1] > q[1]) != (b[1] > q[1])
            && q[0] < a[0] + (q[1] - a[1]) / (b[1] - a[1]) * (b[0] - a[0])
        {
            w = !w;
        }
    }
    w
}

fn pt_seg_d2(p: P, a: P, b: P) -> f64 {
    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
    let l2 = dx * dx + dy * dy;
    let t = if l2 == 0.0 {
        0.0
    } else {
        (((p[0] - a[0]) * dx + (p[1] - a[1]) * dy) / l2).clamp(0.0, 1.0)
    };
    let (x, y) = (a[0] + t * dx - p[0], a[1] + t * dy - p[1]);
    x * x + y * y
}

/// Whether the round stroke a–b of radius `r` touches shape `sh` (outer contour): O(vertices).
fn capsule_touches(a: P, b: P, r: f64, sh: &Shape) -> bool {
    let Some(outer) = sh.first() else {
        return false;
    };
    let n = outer.len();
    if n < 3 {
        return false;
    }
    let r2 = r * r;
    for j in 0..n {
        let (c, d) = (outer[j], outer[(j + 1) % n]);
        if pt_seg_d2(c, a, b) <= r2
            || pt_seg_d2(a, c, d) <= r2
            || pt_seg_d2(b, c, d) <= r2
            || seg_cross(a, b, c, d)
        {
            return true;
        }
    }
    inside(outer, a)
}

/// Whether the ink contours (box `ib`) touch shape `sh` (its outer contour; holes ignored – conservative).
fn touches(ink: &[Contour], ib: &[f64; 4], sh: &Shape) -> bool {
    let Some(outer) = sh.first() else {
        return false;
    };
    if outer.len() < 3 {
        return false;
    }
    let n = outer.len();
    for j in 0..n {
        let (c, d) = (outer[j], outer[(j + 1) % n]);
        if c[0].max(d[0]) < ib[0]
            || c[0].min(d[0]) > ib[2]
            || c[1].max(d[1]) < ib[1]
            || c[1].min(d[1]) > ib[3]
        {
            continue;
        }
        for k in ink {
            let m = k.len();
            for i in 0..m {
                if seg_cross(k[i], k[(i + 1) % m], c, d) {
                    return true;
                }
            }
        }
    }
    ink.iter().any(|k| !k.is_empty() && inside(outer, k[0]))
        || ink.iter().any(|k| inside(k, outer[0]))
}

/// Whether segment a–b comes within `r` of box `bx` (the box grown by `r` on every side, so a little generous at
/// the corners – only a pre-filter).
fn seg_hits_box(a: P, b: P, r: f64, bx: &[f64; 4]) -> bool {
    let (x0, y0, x1, y1) = (bx[0] - r, bx[1] - r, bx[2] + r, bx[3] + r);
    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
    let (mut t0, mut t1) = (0.0_f64, 1.0_f64);
    for (p, q) in [
        (-dx, a[0] - x0),
        (dx, x1 - a[0]),
        (-dy, a[1] - y0),
        (dy, y1 - a[1]),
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

/// Conservative extent of a stroke whose aperture cannot be swept.
fn rough_bbox(t: &ApertureTable, p: &Prim) -> Option<[f64; 4]> {
    let (a, pts) = match p {
        Prim::Line { ap, a, b, .. } => (*ap, vec![fp(*a), fp(*b)]),
        Prim::Arc {
            ap,
            start,
            end,
            center,
            ccw,
            ..
        } => (*ap, arc_line(*start, *end, *center, *ccw)),
        _ => return None,
    };
    let s = t.list.get(a as usize)?.0;
    let r = aperture_shape(t, s)
        .map(|sh| {
            sh.iter()
                .flatten()
                .map(|q| q[0].hypot(q[1]))
                .fold(0.0, f64::max)
        })
        .unwrap_or(0.0);
    let b = bbox(&[pts]);
    Some([b[0] - r, b[1] - r, b[2] + r, b[3] + r])
}

fn to_region(sh: &Shape) -> Option<Vec<RVert>> {
    let conv = |c: &Contour| -> Vec<Pt> {
        let mut v: Vec<Pt> = c
            .iter()
            .map(|p| Pt::new(p[0].round() as Nm, p[1].round() as Nm))
            .collect();
        v.dedup();
        while v.len() > 1 && v.first() == v.last() {
            v.pop();
        }
        v
    };
    let outer = conv(sh.first()?);
    if outer.len() < 3 {
        return None;
    }
    let holes: Vec<Vec<Pt>> = sh[1..].iter().map(conv).filter(|h| h.len() >= 3).collect();
    Some(
        cut_in(&outer, &holes)
            .into_iter()
            .map(RVert::line)
            .collect(),
    )
}

enum Outcome {
    Keep,
    Unsupported,
    Removed,
    Clipped(Vec<Vec<RVert>>),
}

/// Spatial index over the grown openings: a uniform grid of `n × n` cells over their joint box.
struct Index<'a> {
    open: &'a [Shape],
    boxes: Vec<[f64; 4]>,
    ext: [f64; 4],
    n: usize,
    cw: f64,
    ch: f64,
    grid: Vec<Vec<usize>>,
}

fn overlaps(a: &[f64; 4], b: &[f64; 4]) -> bool {
    a[0] <= b[2] && b[0] <= a[2] && a[1] <= b[3] && b[1] <= a[3]
}

impl<'a> Index<'a> {
    fn new(open: &'a [Shape]) -> Self {
        let boxes: Vec<[f64; 4]> = open.iter().map(|s| bbox(s)).collect();
        let ext = bbox(
            &boxes
                .iter()
                .map(|b| vec![[b[0], b[1]], [b[2], b[3]]])
                .collect::<Vec<_>>(),
        );
        let n = (open.len() as f64).sqrt().ceil().max(1.0) as usize;
        let cw = ((ext[2] - ext[0]) / n as f64).max(1.0);
        let ch = ((ext[3] - ext[1]) / n as f64).max(1.0);
        let mut ix = Index {
            open,
            boxes,
            ext,
            n,
            cw,
            ch,
            grid: vec![Vec::new(); n * n],
        };
        for i in 0..ix.boxes.len() {
            let b = ix.boxes[i];
            let (x0, y0) = ix.cell(b[0], b[1]);
            let (x1, y1) = ix.cell(b[2], b[3]);
            for gy in y0..=y1 {
                for gx in x0..=x1 {
                    ix.grid[gy * n + gx].push(i);
                }
            }
        }
        ix
    }

    fn cell(&self, x: f64, y: f64) -> (usize, usize) {
        (
            (((x - self.ext[0]) / self.cw).floor().max(0.0) as usize).min(self.n - 1),
            (((y - self.ext[1]) / self.ch).floor().max(0.0) as usize).min(self.n - 1),
        )
    }

    /// Openings whose box meets `b` (and, for a round stroke, that the stroke reaches).
    fn candidates(&self, b: &[f64; 4], seg: Option<(P, P, f64)>) -> Vec<usize> {
        let (x0, y0) = self.cell(b[0], b[1]);
        let (x1, y1) = self.cell(b[2], b[3]);
        let mut v = Vec::new();
        for gy in y0..=y1 {
            for gx in x0..=x1 {
                for &i in &self.grid[gy * self.n + gx] {
                    let bi = &self.boxes[i];
                    if overlaps(b, bi) && seg.is_none_or(|(a, e, r)| seg_hits_box(a, e, r, bi)) {
                        v.push(i);
                    }
                }
            }
        }
        v.sort_unstable();
        v.dedup();
        v
    }
}

fn clip_one(t: &ApertureTable, ix: &Index, p: &Prim) -> Outcome {
    let geo = match prim_geo(t, p) {
        Geo::Shapes(s) => s,
        Geo::Nothing => return Outcome::Keep,
        Geo::Unsupported => {
            // reported only when its extent (end points grown by the aperture's half-diagonal) reaches an opening
            return match rough_bbox(t, p) {
                Some(b) if overlaps(&b, &ix.ext) && !ix.candidates(&b, None).is_empty() => {
                    Outcome::Unsupported
                }
                _ => Outcome::Keep,
            };
        }
    };
    let contours = oriented(geo);
    let pb = bbox(&contours);
    if !overlaps(&pb, &ix.ext) {
        return Outcome::Keep;
    }
    // a round stroke: only openings the stroke really reaches (long diagonal lines span many boxes)
    let seg = match p {
        Prim::Line { ap, a, b, .. } => match t.list.get(*ap as usize).map(|x| x.0) {
            Some(ApShape::Circle(d)) => Some((fp(*a), fp(*b), d as f64 / 2.0)),
            _ => None,
        },
        _ => None,
    };
    // exact pre-test (distances / edge crossings / containment) – the overlay only sees openings that touch the ink
    let near: Vec<Contour> = ix
        .candidates(&pb, seg)
        .into_iter()
        .filter(|&i| match seg {
            Some((a, b, r)) => capsule_touches(a, b, r, &ix.open[i]),
            None => touches(&contours, &pb, &ix.open[i]),
        })
        .flat_map(|i| oriented(vec![ix.open[i].clone()]))
        .collect();
    if near.is_empty() {
        return Outcome::Keep;
    }
    // one simple contour (capsule, flash, region) needs no union; arcs (several capsules) do
    let ink = if contours.len() == 1 {
        vec![contours]
    } else {
        union(contours)
    };
    let a0 = shapes_area(&ink);
    let cut = oriented(ink).overlay(&near, OverlayRule::Difference, FillRule::NonZero);
    let a1 = shapes_area(&cut);
    // unchanged within the arithmetic noise of the overlay (well below 1 µm² of ink)
    if (a0 - a1).abs() <= 1e3_f64.max(a0 * 1e-9) {
        return Outcome::Keep;
    }
    let regions: Vec<Vec<RVert>> = cut.iter().filter_map(to_region).collect();
    if regions.is_empty() {
        Outcome::Removed
    } else {
        Outcome::Clipped(regions)
    }
}

/// Remove the silk ink of `silk` that lies within `opts.clearance` of an opening of `mask` (same side). Objects
/// are processed on scoped threads (chunks in order; the result is the same for any thread count).
pub fn clip_silk_to_mask(
    silk: &mut LayerImage,
    mask: &LayerImage,
    opts: ClipOptions,
) -> ClipReport {
    let mut rep = ClipReport::default();
    let open = mask_openings(mask, opts.clearance.max(0));
    if open.is_empty() || silk.prims.is_empty() {
        return rep;
    }
    let ix = Index::new(&open);
    silk.text_runs.clear(); // prims are rebuilt below
    let prims = std::mem::take(&mut silk.prims);
    let threads = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(1)
        .clamp(1, 16);
    let chunk = prims.len().div_ceil(threads).max(64);
    let t = &silk.apertures;
    let outcomes: Vec<Outcome> = std::thread::scope(|s| {
        let hs: Vec<_> = prims
            .chunks(chunk)
            .map(|c| {
                let ix = &ix;
                s.spawn(move || c.iter().map(|p| clip_one(t, ix, p)).collect::<Vec<_>>())
            })
            .collect();
        hs.into_iter()
            .flat_map(|h| h.join().expect("silk clip thread panicked"))
            .collect()
    });
    let mut out = Vec::with_capacity(prims.len());
    for (p, o) in prims.into_iter().zip(outcomes) {
        match o {
            Outcome::Keep => out.push(p),
            Outcome::Unsupported => {
                rep.unsupported += 1;
                out.push(p);
            }
            Outcome::Removed => rep.removed += 1,
            Outcome::Clipped(rs) => {
                rep.clipped += 1;
                out.extend(rs.into_iter().map(|pts| Prim::Region {
                    pts,
                    net: None,
                    pad: None,
                }));
            }
        }
    }
    silk.prims = out;
    rep
}
