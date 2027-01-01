//! Outer-layer artwork for the 3D view: copper (tracks, arcs, pads, vias,
//! fills, copper regions, poured polygons) and silkscreen (tracks, arcs,
//! fills, regions) of the top and bottom side as thin extrusions on the
//! board surfaces.
//!
//! No polygon booleans (tr-geom owns those): every primitive becomes its own
//! closed prism and the prisms of one layer are concatenated into one mesh.
//! Overlapping prisms of the same colour render identically to their union;
//! the mesh volume is the sum of the primitive volumes (tests use that).
//! A prism has only its own hole cut there, so copper of another primitive
//! can cover a drill. With a solder mask ([`layer_shapes_on`], the 3D view
//! and the exports) the copper is merged and every drill and board cut-out
//! goes through all of it.
//!
//! Frame: board bottom at z = 0, top at z = thickness (as [`crate::view`]).
//! Top copper sits on the top face (`thickness … thickness + cu`), bottom
//! copper below the bottom face; silkscreen sits on the copper level so it is
//! never hidden by copper. Copper under solder mask is drawn in a mask tint,
//! exposed copper (pads / vias with a mask opening) in the finish colour.
//! Display only: the 35 µm offset is not part of the STEP export.

use crate::brep::{
    arc_sweep, circle, polygon, rect, reverse, rounded_rect, signed_area, slot, Profile, Seg,
};
use crate::from_model::contour_profile;
use crate::mesh::Mesh;
use std::f64::consts::FRAC_1_SQRT_2;
use tr_model::units::to_mm;
use tr_model::{
    Board, Expansion, HoleKind, Layer, PadShape, PadShapeKind, Shape, Side, StackEntry,
};

/// Exposed copper (ENIG-like finish), linear RGB.
pub const COPPER_EXPOSED: [f32; 3] = [0.78, 0.57, 0.22];
/// Copper seen through green solder mask.
pub const COPPER_MASKED: [f32; 3] = [0.10, 0.45, 0.15];
/// Silkscreen.
pub const SILK: [f32; 3] = [0.90, 0.90, 0.88];

/// Options of [`layer_art`].
#[derive(Clone, Debug)]
pub struct LayerArtOptions {
    pub copper: bool,
    pub silkscreen: bool,
    /// Chord tolerance for arcs (mm).
    pub tol: f64,
    /// Copper thickness (mm) when the stack-up has none for an outer layer.
    pub default_copper: f64,
    /// Silkscreen ink thickness (mm).
    pub silk_thickness: f64,
    /// Tracks narrower than this (mm) are skipped (zero-width outline tracks).
    pub min_width: f64,
    /// Solder-mask sheet (needs the board loops: [`layer_shapes_on`] /
    /// [`layer_art_on`]). With a mask the copper of each outer layer is
    /// merged into one set of regions (tr-geom union) in the finish colour
    /// and the mask covers what is not opened; silkscreen moves on top of
    /// the mask.
    pub mask: Option<crate::mask::MaskOptions>,
}

impl Default for LayerArtOptions {
    fn default() -> Self {
        LayerArtOptions {
            copper: true,
            silkscreen: true,
            tol: 0.01,
            default_copper: 0.035,
            silk_thickness: 0.015,
            min_width: 1e-4,
            mask: None,
        }
    }
}

/// Counts of [`layer_art`].
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LayerArtReport {
    pub tracks: usize,
    pub arcs: usize,
    pub pads: usize,
    pub vias: usize,
    pub fills: usize,
    pub regions: usize,
    /// Pieces of poured polygon fill.
    pub pour_pieces: usize,
    /// Polygons without a computed fill (`Polygon::fill == None`).
    pub unpoured: usize,
    /// Pads whose own hole is not inside the land (land drawn without a hole).
    pub pad_hole_outside: usize,
    /// Pads whose hole covers the whole land (nothing drawn).
    pub pad_no_land: usize,
    /// Texts drawn ([`crate::font`]; stroke and TrueType).
    pub texts: usize,
    /// Texts in barcode fonts (not drawn yet).
    pub texts_skipped: usize,
    /// TrueType texts drawn with the stroke font (included in `texts`).
    pub texts_truetype: usize,
    /// Inverted texts drawn as box minus strokes (included in `texts`).
    pub texts_inverted: usize,
    /// Hidden designator / comment texts (`Text::hidden`, tr-model 0.8) – not drawn.
    pub texts_hidden: usize,
    /// Characters without a glyph (drawn as `?`).
    pub glyphs_missing: usize,
    /// Outer copper layers of plane (negative) type – not drawn.
    pub plane_layers_skipped: usize,
    /// Solder-mask openings (pads, untented vias, mask-layer primitives).
    pub mask_openings: usize,
    /// Mask regions (bare + over copper) after the booleans.
    pub mask_pieces: usize,
    pub triangles: usize,
}

/// One layer mesh (board frame, mm).
#[derive(Clone, Debug)]
pub struct LayerMesh {
    /// Layer display name (stack-up name).
    pub name: String,
    pub layer: Layer,
    pub mesh: Mesh,
}

fn mm2(p: tr_model::Point) -> [f64; 2] {
    [to_mm(p.x), to_mm(p.y)]
}

/// Rotate a profile by `deg` about the origin, then translate by `t`.
fn place(p: &Profile, deg: f64, t: [f64; 2]) -> Profile {
    let (s, c) = deg.to_radians().sin_cos();
    let f = |q: [f64; 2]| [q[0] * c - q[1] * s + t[0], q[0] * s + q[1] * c + t[1]];
    p.iter()
        .map(|sg| match *sg {
            Seg::Line { start } => Seg::Line { start: f(start) },
            Seg::Arc { start, center, ccw } => Seg::Arc {
                start: f(start),
                center: f(center),
                ccw,
            },
        })
        .collect()
}

/// Land of a simple pad shape centred on the origin (pad frame, unrotated).
fn simple_land(kind: PadShapeKind, sx: f64, sy: f64) -> Profile {
    let (hx, hy) = (sx / 2.0, sy / 2.0);
    let m = sx.min(sy);
    match kind {
        PadShapeKind::Round => {
            if (sx - sy).abs() < 1e-9 {
                circle([0.0, 0.0], hx)
            } else if sx > sy {
                slot([-(hx - hy), 0.0], [hx - hy, 0.0], sy)
            } else {
                slot([0.0, -(hy - hx)], [0.0, hy - hx], sx)
            }
        }
        PadShapeKind::Rect => rect(-hx, -hy, hx, hy),
        PadShapeKind::RoundedRect { radius_pct } => {
            let r = (radius_pct.min(100) as f64 / 100.0) * m / 2.0;
            if r >= m / 2.0 - 1e-9 {
                simple_land(PadShapeKind::Round, sx, sy)
            } else {
                rounded_rect(-hx, -hy, hx, hy, r)
            }
        }
        PadShapeKind::Octagon => {
            let c = m * (1.0 - FRAC_1_SQRT_2);
            polygon(&[
                [-hx + c, -hy],
                [hx - c, -hy],
                [hx, -hy + c],
                [hx, hy - c],
                [hx - c, hy],
                [-hx + c, hy],
                [-hx, hy - c],
                [-hx, -hy + c],
            ])
        }
        PadShapeKind::Chamfered {
            chamfer_pct,
            corners,
        } => {
            let c = (chamfer_pct.min(100) as f64 / 100.0) * m / 2.0;
            if c <= 1e-9 {
                return rect(-hx, -hy, hx, hy);
            }
            // CCW from bottom-left; bits: 0 TL, 1 TR, 2 BL, 3 BR
            let mut pts = vec![];
            let mut corner = |bit: u8, p: [f64; 2], a: [f64; 2], b: [f64; 2]| {
                if corners & (1 << bit) != 0 {
                    pts.push(a);
                    pts.push(b);
                } else {
                    pts.push(p);
                }
            };
            corner(2, [-hx, -hy], [-hx, -hy + c], [-hx + c, -hy]);
            corner(3, [hx, -hy], [hx - c, -hy], [hx, -hy + c]);
            corner(1, [hx, hy], [hx, hy - c], [hx - c, hy]);
            corner(0, [-hx, hy], [-hx + c, hy], [-hx, hy - c]);
            let mut out: Vec<[f64; 2]> = vec![];
            for p in pts {
                if out
                    .last()
                    .is_none_or(|q: &[f64; 2]| (q[0] - p[0]).hypot(q[1] - p[1]) > 1e-12)
                {
                    out.push(p);
                }
            }
            while out.len() > 1
                && (out[0][0] - out[out.len() - 1][0]).hypot(out[0][1] - out[out.len() - 1][1])
                    <= 1e-12
            {
                out.pop();
            }
            polygon(&out)
        }
    }
}

/// Pad land loops (outer + holes of a custom shape), pad frame unrotated.
fn pad_land(s: &PadShape) -> Vec<Profile> {
    match s {
        PadShape::Simple {
            kind,
            size_x,
            size_y,
            offset,
        } => {
            let (sx, sy) = (to_mm(*size_x), to_mm(*size_y));
            if sx <= 0.0 || sy <= 0.0 {
                return vec![];
            }
            vec![place(&simple_land(*kind, sx, sy), 0.0, mm2(*offset))]
        }
        PadShape::Custom { shape } => shape_loops(shape),
    }
}

fn shape_loops(s: &Shape) -> Vec<Profile> {
    if s.outer.vertices.len() < 2 && !s.outer.has_arcs() {
        return vec![];
    }
    let mut v = vec![contour_profile(&s.outer)];
    v.extend(
        s.holes
            .iter()
            .filter(|h| !h.vertices.is_empty())
            .map(contour_profile),
    );
    v
}

pub(crate) fn pts_of(p: &Profile, tol: f64) -> Vec<[f64; 2]> {
    let mut out = vec![];
    for (i, sg) in p.iter().enumerate() {
        let en = p[(i + 1) % p.len()].start();
        match *sg {
            Seg::Line { start } => out.push(start),
            Seg::Arc { start, center, ccw } => {
                let r = (start[0] - center[0]).hypot(start[1] - center[1]);
                let (a0, d) = arc_sweep(start, en, center, ccw);
                let n = crate::view::arc_steps(r, d, tol).max(2);
                for k in 0..n {
                    let a = a0 + d * k as f64 / n as f64;
                    out.push([center[0] + r * a.cos(), center[1] + r * a.sin()]);
                }
            }
        }
    }
    out
}

fn point_in(poly: &[[f64; 2]], p: [f64; 2]) -> bool {
    let mut inside = false;
    let n = poly.len();
    for i in 0..n {
        let (a, b) = (poly[i], poly[(i + 1) % n]);
        if (a[1] > p[1]) != (b[1] > p[1])
            && p[0] < a[0] + (p[1] - a[1]) / (b[1] - a[1]) * (b[0] - a[0])
        {
            inside = !inside;
        }
    }
    inside
}

fn seg_dist(p: [f64; 2], a: [f64; 2], b: [f64; 2]) -> f64 {
    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
    let l2 = dx * dx + dy * dy;
    let t = if l2 > 0.0 {
        (((p[0] - a[0]) * dx + (p[1] - a[1]) * dy) / l2).clamp(0.0, 1.0)
    } else {
        0.0
    };
    (a[0] + t * dx - p[0]).hypot(a[1] + t * dy - p[1])
}

/// `inner` strictly inside `outer` with a margin (polygonal test).
fn contains(outer: &Profile, inner: &Profile, tol: f64) -> bool {
    let o = pts_of(outer, tol);
    let margin = tol.max(1e-4);
    pts_of(inner, tol).iter().all(|&q| {
        point_in(&o, q) && (0..o.len()).all(|i| seg_dist(q, o[i], o[(i + 1) % o.len()]) > margin)
    })
}

/// `inner` lies in `outer`, its edge may touch or coincide (within the
/// margin of [`contains`]): a hole as large as its land leaves no copper.
fn covered(outer: &Profile, inner: &Profile, tol: f64) -> bool {
    let o = pts_of(outer, tol);
    let margin = tol.max(1e-4);
    pts_of(inner, tol).iter().all(|&q| {
        point_in(&o, q) || (0..o.len()).any(|i| seg_dist(q, o[i], o[(i + 1) % o.len()]) <= margin)
    })
}

/// Hole of a pad in the board frame.
fn pad_hole(pad: &tr_model::Pad) -> Option<Profile> {
    let h = pad.hole?;
    let d = to_mm(h.diameter);
    if d <= 0.0 {
        return None;
    }
    let local = match h.kind {
        HoleKind::Round => circle([0.0, 0.0], d / 2.0),
        HoleKind::Square => rect(-d / 2.0, -d / 2.0, d / 2.0, d / 2.0),
        HoleKind::Slot { length, rotation } => {
            let l = (to_mm(length) - d).max(0.0) / 2.0;
            place(&slot([-l, 0.0], [l, 0.0], d), rotation, [0.0, 0.0])
        }
    };
    let local = place(&local, 0.0, mm2(h.offset));
    Some(place(&local, pad.rotation, mm2(pad.position)))
}

/// Ring band of an arc track (sweep ≤ 180°, inner radius > 0).
fn arc_band(c: [f64; 2], r: f64, a0: f64, a1: f64, w: f64) -> Profile {
    let (ro, ri) = (r + w / 2.0, r - w / 2.0);
    let at = |rad: f64, a: f64| [c[0] + rad * a.cos(), c[1] + rad * a.sin()];
    let (e, s) = (at(r, a1), at(r, a0));
    vec![
        Seg::Arc {
            start: at(ro, a0),
            center: c,
            ccw: true,
        },
        Seg::Arc {
            start: at(ro, a1),
            center: e,
            ccw: true,
        },
        Seg::Arc {
            start: at(ri, a1),
            center: c,
            ccw: false,
        },
        Seg::Arc {
            start: at(ri, a0),
            center: s,
            ccw: true,
        },
    ]
}

/// Loops (each a closed profile, possibly overlapping) of an arc track.
fn arc_pieces(a: &tr_model::Arc, tol: f64) -> Vec<Vec<Profile>> {
    let (c, r, w) = (mm2(a.center), to_mm(a.radius), to_mm(a.width));
    let mut sweep = (a.end_angle - a.start_angle).rem_euclid(360.0);
    if sweep < 1e-9 {
        sweep = 360.0;
    }
    let a0 = a.start_angle.to_radians();
    if sweep >= 360.0 - 1e-9 && r > w / 2.0 + 1e-9 {
        return vec![vec![
            circle(c, r + w / 2.0),
            reverse(&circle(c, r - w / 2.0)),
        ]];
    }
    if r > w / 2.0 + 1e-9 {
        let n = (sweep / 180.0).ceil().max(1.0) as usize;
        let d = sweep.to_radians() / n as f64;
        return (0..n)
            .map(|k| {
                vec![arc_band(
                    c,
                    r,
                    a0 + d * k as f64,
                    a0 + d * (k + 1) as f64,
                    w,
                )]
            })
            .collect();
    }
    // radius ≤ half width: chain of stadiums along the centre line
    let n = crate::view::arc_steps(r.max(1e-6), sweep.to_radians(), tol).max(1);
    let d = sweep.to_radians() / n as f64;
    let at = |t: f64| [c[0] + r * t.cos(), c[1] + r * t.sin()];
    (0..n)
        .map(|k| vec![slot(at(a0 + d * k as f64), at(a0 + d * (k + 1) as f64), w)])
        .collect()
}

/// Profiles of one layer before meshing.
struct Acc {
    items: Vec<(Vec<Profile>, [f32; 3])>,
}

impl Acc {
    fn new() -> Acc {
        Acc { items: vec![] }
    }
    fn add(&mut self, loops: &[Profile], color: [f32; 3]) -> bool {
        if loops.is_empty() || signed_area(&loops[0]).abs() < 1e-12 {
            return false;
        }
        self.items.push((loops.to_vec(), color));
        true
    }
}

/// Stroke width (mm) of a TrueType text drawn with the stroke font when the
/// record carries no usable width: a tenth of the height.
pub const TRUETYPE_STROKE_FRACTION: f64 = 0.1;

/// Texts of layer `l` in the stroke font: one stadium per polyline segment.
/// TrueType texts are drawn with the stroke font too (the tr-out convention,
/// tr-model 0.10 note; counted in `texts_truetype`). Inverted texts
/// (`Text::inverted`, tr-model 0.10) are drawn as their box minus the strokes
/// (tr-geom booleans), box from [`inverted_box`].
fn add_texts(
    b: &Board,
    l: Layer,
    acc: &mut Acc,
    color: [f32; 3],
    o: &LayerArtOptions,
    rep: &mut LayerArtReport,
) {
    for t in b.texts().iter().filter(|t| t.layer == l) {
        if t.hidden {
            rep.texts_hidden += 1;
            continue;
        }
        let h = to_mm(t.height);
        let mut w = to_mm(t.stroke_width);
        match &t.font {
            tr_model::Font::Stroke => {}
            tr_model::Font::TrueType { .. } => {
                if w < o.min_width || w >= h {
                    w = h * TRUETYPE_STROKE_FRACTION;
                }
                rep.texts_truetype += 1;
            }
            _ => {
                rep.texts_skipped += 1;
                continue;
            }
        }
        let w = w.max(o.min_width);
        let s = crate::font::resolve(b, t);
        let laid = crate::font::layout(&s, mm2(t.position), h, w, t.rotation, t.mirrored);
        rep.glyphs_missing += laid.missing;
        let strokes: Vec<Profile> = laid
            .strokes
            .iter()
            .flat_map(|poly| {
                poly.windows(2)
                    .map(|seg| slot(seg[0], seg[1], w))
                    .collect::<Vec<_>>()
            })
            .collect();
        if let Some((mx, my)) = t.inverted {
            let bx = inverted_box(
                &s,
                mm2(t.position),
                h,
                w,
                t.rotation,
                t.mirrored,
                to_mm(mx),
                to_mm(my),
            );
            if knock_out(acc, &bx, &strokes, color, o.tol) {
                rep.texts_inverted += 1;
                rep.texts += 1;
            }
            continue;
        }
        for st in &strokes {
            acc.add(std::slice::from_ref(st), color);
        }
        rep.texts += 1;
    }
}

/// Box of an inverted text (CCW polygon, board mm), in the text's own frame
/// (anchor at the origin, unrotated): the cell `0 … h` above the anchor from
/// x = 0, grown to the ink (strokes ± w/2, so descenders and further lines
/// are inside), then by the margins; mirrored and rotated about the anchor
/// like the text. UNVERIFIED against RefEDA (no reference image of an
/// inverted text yet); an empty text keeps the zero-width cell plus margins.
#[allow(clippy::too_many_arguments)]
pub fn inverted_box(
    text: &str,
    anchor: [f64; 2],
    h: f64,
    w: f64,
    rotation: f64,
    mirrored: bool,
    mx: f64,
    my: f64,
) -> Vec<[f64; 2]> {
    let local = crate::font::layout(text, [0.0, 0.0], h, w, 0.0, false);
    let (mut lo, mut hi): ([f64; 2], [f64; 2]) = ([0.0, 0.0], [0.0, h]);
    for p in local.strokes.iter().flatten() {
        for k in 0..2 {
            lo[k] = lo[k].min(p[k] - w / 2.0);
            hi[k] = hi[k].max(p[k] + w / 2.0);
        }
    }
    let (lo, hi) = ([lo[0] - mx, lo[1] - my], [hi[0] + mx, hi[1] + my]);
    let (s, c) = rotation.to_radians().sin_cos();
    let sx = if mirrored { -1.0 } else { 1.0 };
    let f = |q: [f64; 2]| {
        let x = sx * q[0];
        [anchor[0] + x * c - q[1] * s, anchor[1] + x * s + q[1] * c]
    };
    let mut v = vec![f(lo), f([hi[0], lo[1]]), f(hi), f([lo[0], hi[1]])];
    if mirrored {
        v.reverse();
    }
    v
}

/// Box minus the union of the strokes → regions added to `acc`.
fn knock_out(
    acc: &mut Acc,
    bx: &[[f64; 2]],
    strokes: &[Profile],
    color: [f32; 3],
    tol: f64,
) -> bool {
    use crate::mask;
    let Some(boxs) = mask::shape_of(&[polygon(bx)], tol) else {
        return false;
    };
    let ink = mask::union(&mask::shapes_of(
        strokes.iter().map(std::slice::from_ref),
        tol,
    ));
    let rest = mask::difference(&vec![boxs], &ink);
    let mut any = false;
    for r in mask::regions_of(&rest) {
        any |= acc.add(&r, color);
    }
    any
}

fn copper_thickness(b: &Board, index: u8, default: f64) -> f64 {
    match b.stackup().copper(index) {
        Some(StackEntry::Copper { thickness, .. }) if *thickness > 0 => to_mm(*thickness),
        _ => default,
    }
}

fn mask_open(e: Expansion) -> bool {
    e != Expansion::None
}

/// Drills through the copper of outer layer `index` that are not among the
/// board's own `loops`: blind vias (never drilled through the board) and the
/// drills [`crate::from_model::board_spec`] leaves out of the board because
/// they cross its edge or another drill. A drill of the board is recognised
/// by its centre, so the same hole is never cut twice with other vertices.
fn drills_beside(b: &Board, index: u8, loops: &[Profile]) -> Vec<Profile> {
    // 1 µm cells, looked up with their neighbours
    let centre = |p: &Profile| {
        let n = p.len().max(1) as f64;
        let (x, y) = p
            .iter()
            .fold((0.0, 0.0), |a, s| (a.0 + s.start()[0], a.1 + s.start()[1]));
        ((x / n * 1e3).round() as i64, (y / n * 1e3).round() as i64)
    };
    let mut known: crate::mask::FastMap<(i64, i64), ()> = Default::default();
    for l in loops {
        known.insert(centre(l), ());
    }
    let pads = b
        .pads()
        .iter()
        .filter(|p| p.shape_on(index, b.copper_count()).is_some())
        .filter_map(pad_hole);
    let vias = b
        .vias()
        .iter()
        .filter(|v| v.hole > 0 && v.diameter_on(index).is_some())
        .map(|v| circle(mm2(v.position), to_mm(v.hole) / 2.0));
    pads.chain(vias)
        .filter(|h| {
            let (x, y) = centre(h);
            !(-1..=1).any(|i| (-1..=1).any(|j| known.contains_key(&(x + i, y + j))))
        })
        .collect()
}

/// Copper of outer layer `index` (0 = top, n−1 = bottom) between `z0` and `z1`.
/// `own_holes`: cut each land with its own hole; without it the lands stay
/// full, for a caller that cuts all drills through the merged copper.
fn copper_layer(
    b: &Board,
    index: u8,
    side: Side,
    own_holes: bool,
    o: &LayerArtOptions,
    rep: &mut LayerArtReport,
) -> Acc {
    let n = b.copper_count();
    let l = Layer::Copper(index);
    let mut acc = Acc::new();
    for t in b
        .tracks()
        .iter()
        .filter(|t| t.layer == l && !t.flags.keepout)
    {
        let w = to_mm(t.width);
        if w >= o.min_width && acc.add(&[slot(mm2(t.start), mm2(t.end), w)], COPPER_MASKED) {
            rep.tracks += 1;
        }
    }
    for a in b.arcs().iter().filter(|a| a.layer == l && !a.flags.keepout) {
        if to_mm(a.width) < o.min_width || a.radius <= 0 {
            continue;
        }
        for p in arc_pieces(a, o.tol) {
            acc.add(&p, COPPER_MASKED);
        }
        rep.arcs += 1;
    }
    for f in b
        .fills()
        .iter()
        .filter(|f| f.layer == l && !f.flags.keepout)
    {
        if acc.add(&[contour_profile(&f.contour())], COPPER_MASKED) {
            rep.fills += 1;
        }
    }
    for r in b
        .regions()
        .iter()
        .filter(|r| r.layer == l && r.kind == tr_model::RegionKind::Copper && !r.flags.keepout)
    {
        if acc.add(&shape_loops(&r.shape), COPPER_MASKED) {
            rep.regions += 1;
        }
    }
    for p in b.polygons().iter().filter(|p| p.layer == l) {
        match &p.fill {
            None => rep.unpoured += 1,
            Some(pieces) => {
                for s in pieces {
                    if acc.add(&shape_loops(s), COPPER_MASKED) {
                        rep.pour_pieces += 1;
                    }
                }
            }
        }
    }
    add_texts(b, l, &mut acc, COPPER_MASKED, o, rep);
    for pad in b.pads().iter() {
        let Some(shape) = pad.shape_on(index, n) else {
            continue;
        };
        let land = pad_land(shape);
        if land.is_empty() {
            continue;
        }
        let mut loops: Vec<Profile> = land
            .iter()
            .map(|p| place(p, pad.rotation, mm2(pad.position)))
            .collect();
        if let Some(h) = pad_hole(pad) {
            if contains(&loops[0], &h, o.tol) {
                if own_holes {
                    loops.push(reverse(&h));
                }
            } else if covered(&h, &loops[0], o.tol) {
                rep.pad_no_land += 1;
                continue;
            } else {
                rep.pad_hole_outside += 1;
            }
        }
        let col = if mask_open(pad.solder_mask) {
            COPPER_EXPOSED
        } else {
            COPPER_MASKED
        };
        if acc.add(&loops, col) {
            rep.pads += 1;
        }
    }
    for v in b.vias().iter() {
        let Some(d) = v.diameter_on(index) else {
            continue;
        };
        let (d, h) = (to_mm(d), to_mm(v.hole));
        if d <= 0.0 {
            continue;
        }
        let c = mm2(v.position);
        let mut loops = vec![circle(c, d / 2.0)];
        if h >= d - 2e-4 {
            continue; // the drill leaves no ring
        }
        if h > 0.0 && own_holes {
            loops.push(reverse(&circle(c, h / 2.0)));
        }
        let tented = match side {
            Side::Top => v.tented_top,
            Side::Bottom => v.tented_bottom,
        } || !mask_open(v.solder_mask);
        if acc.add(
            &loops,
            if tented {
                COPPER_MASKED
            } else {
                COPPER_EXPOSED
            },
        ) {
            rep.vias += 1;
        }
    }
    acc
}

fn silk_layer(b: &Board, side: Side, o: &LayerArtOptions, rep: &mut LayerArtReport) -> Acc {
    let l = Layer::Overlay(side);
    let mut acc = Acc::new();
    for t in b.tracks().iter().filter(|t| t.layer == l) {
        let w = to_mm(t.width);
        if w >= o.min_width && acc.add(&[slot(mm2(t.start), mm2(t.end), w)], SILK) {
            rep.tracks += 1;
        }
    }
    for a in b.arcs().iter().filter(|a| a.layer == l) {
        if to_mm(a.width) < o.min_width || a.radius <= 0 {
            continue;
        }
        for p in arc_pieces(a, o.tol) {
            acc.add(&p, SILK);
        }
        rep.arcs += 1;
    }
    for f in b.fills().iter().filter(|f| f.layer == l) {
        if acc.add(&[contour_profile(&f.contour())], SILK) {
            rep.fills += 1;
        }
    }
    for r in b.regions().iter().filter(|r| r.layer == l) {
        if acc.add(&shape_loops(&r.shape), SILK) {
            rep.regions += 1;
        }
    }
    add_texts(b, l, &mut acc, SILK, o, rep);
    acc
}

/// Primitive profiles of one outer layer (board frame, mm) between `z0` and
/// `z1`: every item is a closed region (outer loop + holes) with its colour.
#[derive(Clone, Debug)]
pub struct LayerShapes {
    pub name: String,
    pub layer: Layer,
    pub z0: f64,
    pub z1: f64,
    pub items: Vec<(Vec<Profile>, [f32; 3])>,
}

impl LayerShapes {
    /// Closed prisms of all items concatenated into one mesh.
    pub fn mesh(&self, tol: f64) -> Mesh {
        let mut out = Mesh::default();
        for (loops, color) in &self.items {
            crate::view::extrusion_mesh_into(&mut out, loops, self.z0, self.z1, tol, Some(*color));
        }
        out
    }
}

/// Profiles of the outer-layer artwork of `b` for a board of the given
/// `thickness` (mm; bottom face z = 0). Empty layers are omitted.
pub fn layer_shapes(
    b: &Board,
    thickness: f64,
    o: &LayerArtOptions,
) -> (Vec<LayerShapes>, LayerArtReport) {
    layer_shapes_with(b, thickness, true, o)
}

/// [`layer_shapes`]; `own_holes` as in [`copper_layer`].
fn layer_shapes_with(
    b: &Board,
    thickness: f64,
    own_holes: bool,
    o: &LayerArtOptions,
) -> (Vec<LayerShapes>, LayerArtReport) {
    let mut rep = LayerArtReport::default();
    let mut out = vec![];
    let n = b.copper_count();
    let st = b.stackup();
    let sides: Vec<(Side, u8)> = if n == 0 {
        vec![]
    } else if n == 1 {
        vec![(Side::Top, 0)]
    } else {
        vec![(Side::Top, 0), (Side::Bottom, n - 1)]
    };
    let mut cu_level = [0.0f64; 2];
    for &(side, index) in &sides {
        let cu = copper_thickness(b, index, o.default_copper);
        cu_level[(side == Side::Bottom) as usize] = cu;
        if !o.copper {
            continue;
        }
        if st.copper_kind(index) == Some(tr_model::CopperKind::Plane) {
            rep.plane_layers_skipped += 1;
            continue;
        }
        let (z0, z1) = match side {
            Side::Top => (thickness, thickness + cu),
            Side::Bottom => (-cu, 0.0),
        };
        let acc = copper_layer(b, index, side, own_holes, o, &mut rep);
        if !acc.items.is_empty() {
            out.push(LayerShapes {
                name: st.layer_name(Layer::Copper(index)),
                layer: Layer::Copper(index),
                z0,
                z1,
                items: acc.items,
            });
        }
    }
    if o.silkscreen {
        for side in [Side::Top, Side::Bottom] {
            // silkscreen sits on the copper level of its side (single-sided boards: bottom ink on the bare face)
            let cu = cu_level[(side == Side::Bottom) as usize];
            let (z0, z1) = match side {
                Side::Top => (thickness + cu, thickness + cu + o.silk_thickness),
                Side::Bottom => (-cu - o.silk_thickness, -cu),
            };
            let acc = silk_layer(b, side, o, &mut rep);
            if !acc.items.is_empty() {
                out.push(LayerShapes {
                    name: st.layer_name(Layer::Overlay(side)),
                    layer: Layer::Overlay(side),
                    z0,
                    z1,
                    items: acc.items,
                });
            }
        }
    }
    (out, rep)
}

/// Pad land grown by `e` mm, exact (with arcs) for round / obround, rect and
/// rounded-rect pads; `None` for the other kinds (polygon offset instead).
fn grown_land(s: &PadShape, e: f64) -> Option<Profile> {
    let PadShape::Simple {
        kind,
        size_x,
        size_y,
        offset,
    } = s
    else {
        return None;
    };
    let (sx, sy) = (to_mm(*size_x), to_mm(*size_y));
    let (gx, gy) = (sx + 2.0 * e, sy + 2.0 * e);
    if gx <= 0.0 || gy <= 0.0 {
        return None;
    }
    let r0 = match *kind {
        PadShapeKind::Round => {
            return Some(place(
                &simple_land(PadShapeKind::Round, gx, gy),
                0.0,
                mm2(*offset),
            ))
        }
        PadShapeKind::Rect => 0.0,
        PadShapeKind::RoundedRect { radius_pct } => {
            (radius_pct.min(100) as f64 / 100.0) * sx.min(sy) / 2.0
        }
        _ => return None,
    };
    let r = (r0 + e).max(0.0);
    let land = if r >= gx.min(gy) / 2.0 - 1e-9 {
        simple_land(PadShapeKind::Round, gx, gy)
    } else {
        rounded_rect(-gx / 2.0, -gy / 2.0, gx / 2.0, gy / 2.0, r)
    };
    Some(place(&land, 0.0, mm2(*offset)))
}

/// Mask openings of one side: pad lands grown by the pad's mask expansion on that side
/// (none for `Expansion::None`), untented vias, primitives on the solder-mask
/// layer (positive = opening).
fn mask_openings(
    b: &Board,
    index: u8,
    side: Side,
    o: &LayerArtOptions,
    rep: &mut LayerArtReport,
    idx: &mut crate::mask::ArcIndex,
) -> tr_geom::boolean::Shapes {
    let n = b.copper_count();
    let mut out: Vec<Vec<Profile>> = vec![];
    let mut grown = vec![];
    for pad in b.pads().iter() {
        if pad.shape_on(index, n).is_none() {
            continue;
        }
        let Some((pad, e)) = b.pad_mask_opening(pad, side) else {
            continue;
        };
        let Some(shape) = pad.shape_on(index, n) else {
            continue;
        };
        if let Some(g) = grown_land(shape, to_mm(e)) {
            out.push(vec![place(&g, pad.rotation, mm2(pad.position))]);
            rep.mask_openings += 1;
            continue;
        }
        let land = pad_land(shape);
        if land.is_empty() {
            continue;
        }
        let loops: Vec<Profile> = land
            .iter()
            .map(|p| place(p, pad.rotation, mm2(pad.position)))
            .collect();
        if let Some(s) = crate::mask::shape_of(&loops, o.tol) {
            grown.extend(crate::mask::offset(&vec![s], to_mm(e), o.tol));
            rep.mask_openings += 1;
        }
    }
    for v in b.vias().iter() {
        // tr-model 0.6: tented / Expansion::None → None; rules resolved per side (IsVia, net, layer scopes)
        let Some((v, e)) = b.via_mask_opening(v, side) else {
            continue;
        };
        let Some(d) = v.diameter_on(index) else {
            continue;
        };
        let r = to_mm(d) / 2.0 + to_mm(e);
        if r <= 0.0 {
            continue;
        }
        out.push(vec![circle(mm2(v.position), r)]);
        rep.mask_openings += 1;
    }
    let l = Layer::SolderMask(side);
    for t in b.tracks().iter().filter(|t| t.layer == l) {
        let w = to_mm(t.width);
        if w >= o.min_width {
            out.push(vec![slot(mm2(t.start), mm2(t.end), w)]);
            rep.mask_openings += 1;
        }
    }
    for a in b.arcs().iter().filter(|a| a.layer == l) {
        if to_mm(a.width) < o.min_width || a.radius <= 0 {
            continue;
        }
        out.extend(arc_pieces(a, o.tol));
        rep.mask_openings += 1;
    }
    for f in b.fills().iter().filter(|f| f.layer == l) {
        out.push(vec![contour_profile(&f.contour())]);
        rep.mask_openings += 1;
    }
    for r in b.regions().iter().filter(|r| r.layer == l) {
        let lp = shape_loops(&r.shape);
        if !lp.is_empty() {
            out.push(lp);
            rep.mask_openings += 1;
        }
    }
    let mut s = crate::mask::shapes_of_rec(out.iter().map(|r| r.as_slice()), o.tol, idx);
    s.extend(grown);
    s
}

/// [`layer_shapes`] with the solder mask of `o.mask` (when set): the board
/// region comes from `board_loops` (outline first, then cut-outs / holes /
/// slots – [`crate::assembly::BoardSpec::loops`]).
///
/// Per side: copper merged (finish colour) with every drill and board cut-out
/// taken out of it, whichever primitive covers it, mask on bare laminate
/// (`<mask layer name>`, `th … th + t` / `−t … 0`), mask on copper
/// (`<mask layer name> (over copper)`, on the copper level), silkscreen on
/// top of the mask.
pub fn layer_shapes_on(
    b: &Board,
    board_loops: &[Profile],
    thickness: f64,
    o: &LayerArtOptions,
) -> (Vec<LayerShapes>, LayerArtReport) {
    let Some(mo) = &o.mask else {
        return layer_shapes(b, thickness, o);
    };
    let (mut out, mut rep) = layer_shapes_with(b, thickness, false, o);
    let n = b.copper_count();
    let st = b.stackup();
    let sides: Vec<(Side, u8)> = if n == 0 {
        vec![]
    } else if n == 1 {
        vec![(Side::Top, 0)]
    } else {
        vec![(Side::Top, 0), (Side::Bottom, n - 1)]
    };
    let mut board_idx = crate::mask::ArcIndex::default();
    let board = crate::mask::board_region_rec(board_loops, o.tol, &mut board_idx);
    let t = mo.thickness;
    let mut masks = vec![];
    // booleans of the two sides are independent: one scoped thread per side
    type Regions = Vec<Vec<Profile>>;
    let side_masks: Vec<([Regions; 3], LayerArtReport)> = {
        let out_ref = &out;
        let board = &board;
        let board_idx = &board_idx;
        let work = move |side: Side, index: u8| {
            let mut r = LayerArtReport::default();
            let mut idx = board_idx.clone();
            let copper: tr_geom::boolean::Shapes =
                match out_ref.iter().find(|l| l.layer == Layer::Copper(index)) {
                    Some(l) => crate::mask::shapes_of_rec(
                        l.items.iter().map(|(l, _)| l.as_slice()),
                        o.tol,
                        &mut idx,
                    ),
                    None if st.copper_kind(index) == Some(tr_model::CopperKind::Plane) => vec![],
                    None => {
                        let acc =
                            copper_layer(b, index, side, false, o, &mut LayerArtReport::default());
                        crate::mask::shapes_of_rec(
                            acc.items.iter().map(|(l, _)| l.as_slice()),
                            o.tol,
                            &mut idx,
                        )
                    }
                };
            let open = mask_openings(b, index, side, o, &mut r, &mut idx);
            // the vertices of the board's own loops are in `board_idx` already
            let through = board_loops.get(1..).unwrap_or_default();
            let mut drills =
                crate::mask::shapes_of(through.iter().map(std::slice::from_ref), o.tol);
            let beside = drills_beside(b, index, through);
            drills.extend(crate::mask::shapes_of_rec(
                beside.iter().map(std::slice::from_ref),
                o.tol,
                &mut idx,
            ));
            let m = crate::mask::side_mask(board, &copper, &drills, &open);
            let back = |s: &tr_geom::boolean::Shapes| crate::mask::regions_of_arcs(s, &idx, o.tol);
            ([back(&m.copper), back(&m.bare), back(&m.over)], r)
        };
        std::thread::scope(|sc| {
            let hs: Vec<_> = sides
                .iter()
                .map(|&(side, index)| sc.spawn(move || work(side, index)))
                .collect();
            hs.into_iter()
                .map(|h| h.join().expect("mask worker panicked"))
                .collect()
        })
    };
    for ((side, index), ([copper, bare, over], r)) in sides.iter().copied().zip(side_masks) {
        rep.mask_openings += r.mask_openings;
        let cu = copper_thickness(b, index, o.default_copper);
        if let Some(p) = out.iter().position(|l| l.layer == Layer::Copper(index)) {
            out[p].items = copper.into_iter().map(|r| (r, COPPER_EXPOSED)).collect();
        }
        let name = st.layer_name(Layer::SolderMask(side));
        let (bare_z, over_z) = match side {
            Side::Top => (
                (thickness, thickness + t),
                (thickness + cu, thickness + cu + t),
            ),
            Side::Bottom => ((-t, 0.0), (-cu - t, -cu)),
        };
        let bare: Vec<_> = bare
            .into_iter()
            .map(|r| (r, crate::mask::MASK_BARE))
            .collect();
        let over: Vec<_> = over
            .into_iter()
            .map(|r| (r, crate::mask::MASK_OVER))
            .collect();
        rep.mask_pieces += bare.len() + over.len();
        if !bare.is_empty() {
            masks.push(LayerShapes {
                name: name.clone(),
                layer: Layer::SolderMask(side),
                z0: bare_z.0,
                z1: bare_z.1,
                items: bare,
            });
        }
        if !over.is_empty() {
            masks.push(LayerShapes {
                name: format!("{name} (over copper)"),
                layer: Layer::SolderMask(side),
                z0: over_z.0,
                z1: over_z.1,
                items: over,
            });
        }
    }
    for l in out.iter_mut() {
        match l.layer {
            Layer::Overlay(Side::Top) => {
                l.z0 += t;
                l.z1 += t;
            }
            Layer::Overlay(Side::Bottom) => {
                l.z0 -= t;
                l.z1 -= t;
            }
            _ => {}
        }
    }
    out.extend(masks);
    (out, rep)
}

/// Layer meshes on the available cores (work queue, largest layers first):
/// the mask sheets carry the big constrained triangulations.
fn meshes_parallel(shapes: &[LayerShapes], tol: f64) -> Vec<LayerMesh> {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Mutex;
    let workers = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(1)
        .min(shapes.len())
        .max(1);
    let size = |l: &LayerShapes| {
        l.items
            .iter()
            .flat_map(|i| i.0.iter())
            .map(|p| p.len())
            .sum::<usize>()
    };
    let mut order: Vec<usize> = (0..shapes.len()).collect();
    order.sort_by_key(|&i| std::cmp::Reverse(size(&shapes[i])));
    let next = AtomicUsize::new(0);
    let done: Mutex<Vec<Option<Mesh>>> = Mutex::new(vec![None; shapes.len()]);
    std::thread::scope(|sc| {
        for _ in 0..workers {
            sc.spawn(|| loop {
                let k = next.fetch_add(1, Ordering::Relaxed);
                let Some(&i) = order.get(k) else { break };
                let m = shapes[i].mesh(tol);
                done.lock().unwrap()[i] = Some(m);
            });
        }
    });
    let done = done.into_inner().unwrap();
    shapes
        .iter()
        .zip(done)
        .map(|(l, m)| LayerMesh {
            name: l.name.clone(),
            layer: l.layer,
            mesh: m.unwrap_or_default(),
        })
        .collect()
}

/// [`layer_art`] with the solder mask (see [`layer_shapes_on`]).
pub fn layer_art_on(
    b: &Board,
    board_loops: &[Profile],
    thickness: f64,
    o: &LayerArtOptions,
) -> (Vec<LayerMesh>, LayerArtReport) {
    let (shapes, mut rep) = layer_shapes_on(b, board_loops, thickness, o);
    let out: Vec<LayerMesh> = if o.mask.is_some() {
        meshes_parallel(&shapes, o.tol)
    } else {
        shapes
            .iter()
            .map(|l| LayerMesh {
                name: l.name.clone(),
                layer: l.layer,
                mesh: l.mesh(o.tol),
            })
            .collect()
    };
    rep.triangles = out.iter().map(|l| l.mesh.triangles()).sum();
    (out, rep)
}

/// Artwork meshes of the outer layers of `b` for a board of the given
/// `thickness` (mm; bottom face z = 0). Empty layers are omitted. The mask
/// option needs the board loops – use [`layer_art_on`].
pub fn layer_art(
    b: &Board,
    thickness: f64,
    o: &LayerArtOptions,
) -> (Vec<LayerMesh>, LayerArtReport) {
    let (shapes, mut rep) = layer_shapes(b, thickness, o);
    let out: Vec<LayerMesh> = shapes
        .iter()
        .map(|l| LayerMesh {
            name: l.name.clone(),
            layer: l.layer,
            mesh: l.mesh(o.tol),
        })
        .collect();
    rep.triangles = out.iter().map(|l| l.mesh.triangles()).sum();
    (out, rep)
}

/// One STEP part per layer: every item a MANIFOLD_SOLID_BREP (prism between
/// the layer's `z0` / `z1`, board frame), one colour per part (the colour of
/// the layer's exposed copper / ink). Overlapping primitives stay separate
/// solids (no booleans). Keyed by `layer-<name>`.
pub fn layer_step_models(shapes: &[LayerShapes]) -> Vec<(String, String, crate::p21::StepFile)> {
    shapes
        .iter()
        .map(|l| {
            let pname = layer_part_name(l);
            let color = layer_color(l);
            let f = crate::assembly::part_file(
                &pname,
                |wr| {
                    l.items
                        .iter()
                        .enumerate()
                        .map(|(i, (loops, _))| {
                            crate::brep::extrude(
                                wr,
                                crate::geom::Transform::IDENTITY,
                                loops,
                                l.z0,
                                l.z1,
                                &format!("{pname}_{i}"),
                            )
                        })
                        .collect()
                },
                Some(color),
            );
            (format!("layer-{}", l.name), l.name.clone(), f)
        })
        .collect()
}

fn layer_part_name(l: &LayerShapes) -> String {
    l.name
        .to_uppercase()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
        .collect()
}

fn layer_color(l: &LayerShapes) -> [f64; 3] {
    let c = match l.layer {
        Layer::Overlay(_) => SILK,
        Layer::SolderMask(_) => l
            .items
            .first()
            .map(|i| i.1)
            .unwrap_or(crate::mask::MASK_BARE),
        _ => COPPER_EXPOSED,
    };
    c.map(|c| c as f64)
}

/// Layers as parts generated straight into a (streaming) assembly export –
/// same solids, names and colours as [`layer_step_models`], without building
/// an intermediate STEP graph per layer.
pub fn layer_generated_parts(shapes: &[LayerShapes]) -> Vec<crate::assembly::GeneratedPart<'_>> {
    shapes
        .iter()
        .map(|l| {
            let pname = layer_part_name(l);
            let color = layer_color(l);
            crate::assembly::GeneratedPart {
                name: l.name.clone(),
                product: pname.clone(),
                build: Box::new(move |wr: &mut crate::brep::Writer| {
                    l.items
                        .iter()
                        .enumerate()
                        .map(|(i, (loops, _))| {
                            (
                                crate::brep::extrude(
                                    wr,
                                    crate::geom::Transform::IDENTITY,
                                    loops,
                                    l.z0,
                                    l.z1,
                                    &format!("{pname}_{i}"),
                                ),
                                Some(color),
                            )
                        })
                        .collect()
                }),
            }
        })
        .collect()
}
/// Area (mm²) of a pad land as drawn by [`layer_art`] (land minus own hole);
/// for tests and the coverage view.
pub fn land_area(pad: &tr_model::Pad, index: u8, copper_count: u8, tol: f64) -> f64 {
    let Some(s) = pad.shape_on(index, copper_count) else {
        return 0.0;
    };
    let land = pad_land(s);
    if land.is_empty() {
        return 0.0;
    }
    let mut a =
        signed_area(&land[0]).abs() - land[1..].iter().map(|l| signed_area(l).abs()).sum::<f64>();
    if let Some(h) = pad_hole(pad) {
        let outer = place(&land[0], pad.rotation, mm2(pad.position));
        if contains(&outer, &h, tol) {
            a -= signed_area(&h).abs();
        } else if covered(&h, &outer, tol) {
            return 0.0;
        }
    }
    a
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f64::consts::PI;

    #[test]
    fn simple_lands_have_expected_area() {
        let a = |k, x, y| signed_area(&simple_land(k, x, y));
        assert!((a(PadShapeKind::Rect, 2.0, 1.0) - 2.0).abs() < 1e-12);
        assert!((a(PadShapeKind::Round, 1.0, 1.0) - PI / 4.0).abs() < 1e-3);
        assert!((a(PadShapeKind::Round, 2.0, 1.0) - (1.0 + PI / 4.0)).abs() < 1e-3);
        assert!((a(PadShapeKind::Round, 1.0, 3.0) - (2.0 + PI / 4.0)).abs() < 1e-3);
        // regular octagon of width 1: 2(√2 − 1)
        assert!((a(PadShapeKind::Octagon, 1.0, 1.0) - 2.0 * (2f64.sqrt() - 1.0)).abs() < 1e-12);
        // rounded rect 2×1, 50 % → r = 0.25
        let rr = 2.0 - (4.0 - PI) * 0.25 * 0.25;
        assert!((a(PadShapeKind::RoundedRect { radius_pct: 50 }, 2.0, 1.0) - rr).abs() < 1e-3);
        // 100 % → stadium
        assert!(
            (a(PadShapeKind::RoundedRect { radius_pct: 100 }, 2.0, 1.0) - (1.0 + PI / 4.0)).abs()
                < 1e-3
        );
        // chamfer 50 % on two corners of 2×1: c = 0.25, each removes c²/2
        let ch = a(
            PadShapeKind::Chamfered {
                chamfer_pct: 50,
                corners: 0b0101,
            },
            2.0,
            1.0,
        );
        assert!((ch - (2.0 - 0.0625)).abs() < 1e-12, "{ch}");
        // all four corners at 100 % on a square: diamond
        let d = a(
            PadShapeKind::Chamfered {
                chamfer_pct: 100,
                corners: 0b1111,
            },
            1.0,
            1.0,
        );
        assert!((d - 0.5).abs() < 1e-12, "{d}");
        for k in [
            PadShapeKind::Rect,
            PadShapeKind::Octagon,
            PadShapeKind::Chamfered {
                chamfer_pct: 30,
                corners: 0b1010,
            },
        ] {
            assert!(a(k, 1.5, 0.7) > 0.0, "{k:?} must be CCW");
        }
    }

    #[test]
    fn exact_arc_areas() {
        assert!((signed_area(&circle([3.0, -2.0], 1.5)) - PI * 2.25).abs() < 1e-12);
        assert!((signed_area(&reverse(&circle([0.0, 0.0], 1.0))) + PI).abs() < 1e-12);
        assert!((signed_area(&slot([0.0, 0.0], [2.0, 0.0], 1.0)) - (2.0 + PI / 4.0)).abs() < 1e-12);
        assert!(
            (signed_area(&rounded_rect(0.0, 0.0, 4.0, 3.0, 0.5)) - (12.0 - (4.0 - PI) * 0.25))
                .abs()
                < 1e-12
        );
    }

    #[test]
    fn arc_band_area() {
        let a = tr_model::Arc {
            id: tr_model::ArcId(1),
            layer: Layer::Copper(0),
            center: tr_model::Point::mm(0.0, 0.0),
            radius: tr_model::mm(2.0),
            start_angle: 10.0,
            end_angle: 280.0,
            width: tr_model::mm(0.4),
            net: None,
            component: None,
            flags: Default::default(),
            union_index: 0,
        };
        let pieces = arc_pieces(&a, 0.001);
        assert_eq!(pieces.len(), 2);
        // annulus sector + one full cap disc (two half caps per band, joint caps overlap: + one extra disc)
        let band: f64 = pieces.iter().map(|p| signed_area(&p[0])).sum();
        let exact = 270f64.to_radians() * 2.0 * 0.4 + PI * 0.04 + PI * 0.04;
        assert!((band - exact).abs() < 1e-9, "{band} vs {exact}");
    }
}
