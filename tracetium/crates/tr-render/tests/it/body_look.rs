//! QUEUE Q-437: the look of 3D bodies in the 2D board view, against the values measured in the reference tool –
//! colours, strengths, hatch period and direction, draw order, visibility. The frame is rebuilt on the CPU from
//! egui's own triangles (device pixel centres, premultiplied "over", the GPU's fill rule for shared edges), so the
//! numbers are pixel values, the same on every machine. Synthetic boards only.
use egui::epaint::{ClippedPrimitive, Primitive};
use egui::{Context, LayerId, Pos2, Rect};
use tr_model::layer::{Layer, Side};
use tr_model::units::{mm, Point, Rect as WRect};
use tr_model::{BoardBuilder, BodyModel, Contour, Hole, HoleKind, PadShape, PadShapeKind};
use tr_render::board::{build_scene, paint_board, paint_mono};
use tr_render::viewcfg::{self, ObjClass, ObjLook, SysColor, ViewStyle};
use tr_render::{PaintStats, View};

const MECH1: Layer = Layer::Mechanical(1);
const TOP: Layer = Layer::Copper(0);
const BOTTOM: Layer = Layer::Copper(1);
const OVERLAY: Layer = Layer::Overlay(Side::Top);
/// Side of the square window in points.
const WIN: f32 = 400.0;

type Rgb = [u8; 3];
const BLACK: Rgb = [0, 0, 0];
const MAGENTA: Rgb = [255, 0, 255];
const YELLOW: Rgb = [255, 255, 0];
const RED: Rgb = [255, 0, 0];
const BLUE: Rgb = [0, 0, 255];
const GREY: Rgb = [192, 192, 192];

/// The colours of the measured configuration.
fn style() -> ViewStyle {
    let mut s = ViewStyle::default();
    for (k, c) in [
        ("Top Layer", RED),
        ("Bottom Layer", BLUE),
        ("Top Overlay", YELLOW),
        ("Mechanical 1", MAGENTA),
        ("Mechanical 3", [0x6a, 0xa8, 0x4f]),
        ("Multi-Layer", GREY),
    ] {
        s.layer_colors.insert(k.into(), c);
    }
    s.system_colors.insert(SysColor::Background, BLACK);
    s.system_colors.insert(SysColor::BoardOutline, BLACK);
    s
}

fn look(hidden: bool, draft: bool, transparency: u8) -> ViewStyle {
    let mut s = style();
    let l = ObjLook {
        hidden,
        draft,
        transparency,
    };
    s.set_look(ObjClass::Bodies, l);
    s
}

struct Picture {
    w: usize,
    px: Vec<[f32; 3]>,
    st: PaintStats,
}

impl Picture {
    fn at(&self, x: usize, y: usize) -> Rgb {
        self.px[y * self.w + x].map(|c| (c * 255.0).round() as u8)
    }
    /// Every colour of the window `x0..x1` × `y0..y1`.
    fn colours(&self, x: (usize, usize), y: (usize, usize)) -> std::collections::BTreeSet<Rgb> {
        (y.0..y.1)
            .flat_map(|j| (x.0..x.1).map(move |i| (i, j)))
            .map(|(i, j)| self.at(i, j))
            .collect()
    }
    /// The columns of row `y` whose pixel is exactly `c`.
    fn columns(&self, y: usize, x: (usize, usize), c: Rgb) -> Vec<usize> {
        (x.0..x.1).filter(|i| self.at(*i, y) == c).collect()
    }
}

/// Fill `prims` into a square of `w` device pixels. A pixel centre on an edge shared by two triangles belongs to one
/// of them, as on a GPU.
fn rasterise(prims: &[ClippedPrimitive], ppp: f32, w: usize) -> Vec<[f32; 3]> {
    let mut out = vec![[0f32; 3]; w * w];
    for p in prims {
        let Primitive::Mesh(m) = &p.primitive else {
            continue;
        };
        for t in m.indices.chunks_exact(3) {
            let mut v = [0, 1, 2].map(|k| m.vertices[t[k] as usize]);
            let d = |q: &egui::epaint::Vertex| {
                (q.pos.x as f64 * ppp as f64, q.pos.y as f64 * ppp as f64)
            };
            let cross = |a: (f64, f64), b: (f64, f64), c: (f64, f64)| {
                (b.0 - a.0) * (c.1 - a.1) - (c.0 - a.0) * (b.1 - a.1)
            };
            if cross(d(&v[0]), d(&v[1]), d(&v[2])) < 0.0 {
                v.swap(1, 2);
            }
            let q = [d(&v[0]), d(&v[1]), d(&v[2])];
            let area = cross(q[0], q[1], q[2]);
            if area < 1e-9 {
                continue;
            }
            let lim = |f: fn(f64, f64) -> f64, k: fn(&(f64, f64)) -> f64| {
                q.iter().map(k).reduce(f).unwrap().clamp(0.0, w as f64)
            };
            let (x0, x1) = (
                lim(f64::min, |p| p.0).floor(),
                lim(f64::max, |p| p.0).ceil(),
            );
            let (y0, y1) = (
                lim(f64::min, |p| p.1).floor(),
                lim(f64::max, |p| p.1).ceil(),
            );
            for y in y0 as usize..y1 as usize {
                for x in x0 as usize..x1 as usize {
                    let c = (x as f64 + 0.5, y as f64 + 0.5);
                    let weight = |a: (f64, f64), b: (f64, f64)| {
                        let e = cross(a, b, c);
                        // top-left rule (y down): the other triangle of the edge has it the other way round
                        let owns = b.1 < a.1 || (b.1 == a.1 && b.0 > a.0);
                        (e > 1e-6 || (e.abs() <= 1e-6 && owns)).then_some(e / area)
                    };
                    let (Some(l0), Some(l1), Some(l2)) =
                        (weight(q[1], q[2]), weight(q[2], q[0]), weight(q[0], q[1]))
                    else {
                        continue;
                    };
                    let ch = |k: usize| {
                        ((v[0].color[k] as f64 * l0
                            + v[1].color[k] as f64 * l1
                            + v[2].color[k] as f64 * l2)
                            / 255.0) as f32
                    };
                    let px = &mut out[y * w + x];
                    for (k, c) in px.iter_mut().enumerate() {
                        *c = ch(k) + *c * (1.0 - ch(3));
                    }
                }
            }
        }
    }
    out
}

/// One frame of `board`, `px_per_mm` points per millimetre around the origin.
fn frame(
    board: &tr_model::Board,
    s: &ViewStyle,
    current: Option<Layer>,
    visible: &dyn Fn(Layer) -> bool,
    px_per_mm: f64,
    ppp: f32,
    grey: Option<egui::Color32>,
) -> Picture {
    viewcfg::set_current(s);
    let scene = build_scene(board);
    let ctx = Context::default();
    let mut raw = egui::RawInput::default();
    raw.viewports
        .entry(egui::ViewportId::ROOT)
        .or_default()
        .native_pixels_per_point = Some(ppp);
    let mut st = PaintStats::default();
    let mut full = ctx.run_ui(raw, |ui| {
        let painter = ui.ctx().layer_painter(LayerId::background());
        let mut v = View::new(Rect::from_min_max(Pos2::ZERO, Pos2::new(WIN, WIN)));
        v.scale = px_per_mm / mm(1.0) as f64;
        st = match grey {
            Some(g) => paint_mono(&painter, &v, &scene, visible, current, g),
            None => paint_board(&painter, &v, &scene, visible, current),
        };
    });
    viewcfg::set_current(&ViewStyle::default());
    assert_eq!(full.pixels_per_point, ppp);
    full.textures_delta.clear();
    let prims = ctx.tessellate(std::mem::take(&mut full.shapes), ppp);
    let w = (WIN * ppp).round() as usize;
    Picture {
        w,
        px: rasterise(&prims, ppp, w),
        st,
    }
}

fn shot(board: &tr_model::Board, s: &ViewStyle, current: Layer) -> Picture {
    frame(board, s, Some(current), &|_| true, 10.0, 1.0, None)
}

fn body(b: &mut BoardBuilder, layer: Layer, side: Side, model: BodyModel, outline: Contour) -> u64 {
    let id = b.add_body(None, layer, side, model, Point::ORIGIN, [0.0; 3], 0);
    b.body_mut(id).unwrap().outline = outline;
    id.0
}

fn rect(x0: f64, y0: f64, x1: f64, y1: f64) -> Contour {
    Contour::rect(WRect::new(Point::mm(x0, y0), Point::mm(x1, y1)))
}

fn builder() -> BoardBuilder {
    let mut b = BoardBuilder::new(2, mm(1.6));
    // outside the window
    b.outline_rect(WRect::new(Point::mm(-90.0, -90.0), Point::mm(90.0, 90.0)));
    b
}

/// One body on Mechanical 1 whose edges run through pixel centres at 10 px/mm (49.5 … 350.5).
fn one_body() -> tr_model::Board {
    let mut b = builder();
    let o = rect(-15.05, -15.05, 15.05, 15.05);
    body(&mut b, MECH1, Side::Top, BodyModel::Extruded, o);
    b.build()
}

/// The body of [`one_body`] with a 2 mm bar per layer across it (centre rows 100, 150, 200, 250) and, in row 300,
/// an SMD pad (column 150) and a through-hole pad (column 250).
fn stack() -> tr_model::Board {
    let mut b = builder();
    let o = rect(-15.05, -15.05, 15.05, 15.05);
    body(&mut b, MECH1, Side::Top, BodyModel::Extruded, o);
    for (l, y) in [(TOP, 10.0), (BOTTOM, 5.0), (OVERLAY, 0.0), (MECH1, -5.0)] {
        b.add_track(l, Point::mm(-18.0, y), Point::mm(18.0, y), mm(2.0), None);
    }
    let square = || PadShape::Simple {
        kind: PadShapeKind::Rect,
        size_x: mm(4.0),
        size_y: mm(4.0),
        offset: Point::ORIGIN,
    };
    b.add_smd_pad(None, "1", Point::mm(-5.0, -10.0), TOP, square(), None);
    let hole = Hole {
        diameter: mm(0.5),
        kind: HoleKind::Round,
        plated: true,
        offset: Point::ORIGIN,
        tol_plus: 0,
        tol_minus: 0,
    };
    b.add_th_pad(None, "2", Point::mm(5.0, -10.0), square(), hole, None);
    b.build()
}

/// The hatch lines (pixels at the full strength `c`) in the window: 8 px apart in a row and in a column, one pixel
/// further right in the next row.
fn assert_hatch(p: &Picture, c: Rgb, x: (usize, usize), y: usize) {
    let cols = p.columns(y, x, c);
    assert!(cols.len() >= 5, "hatch lines in row {y}: {cols:?}");
    assert!(cols.windows(2).all(|w| w[1] - w[0] == 8), "{cols:?}");
    for i in &cols[..cols.len() - 1] {
        assert_eq!(p.at(i + 1, y + 1), c, "down to the right");
        assert_eq!(p.at(*i, y + 8), c, "8 px vertically");
        assert_eq!(p.at(i + 4, y), BLACK, "nothing between the lines");
    }
}

#[test]
fn the_hatch_has_the_measured_strength_period_and_direction() {
    let p = shot(&one_body(), &style(), TOP);
    assert_eq!((p.st.bodies, p.st.hatched_bodies), (1, 1));
    assert_hatch(&p, [154, 0, 154], (60, 340), 120);
    let peak = p.colours((60, 340), (60, 340)).into_iter().max().unwrap();
    assert_eq!(peak, [154, 0, 154], "the strongest pixel of the fill");
    assert_eq!(p.colours((0, 48), (0, 400)), [BLACK].into(), "outside");
    // Mechanical 3 (6A A8 4F): measured peak about 62, 97, 46
    let mut b = builder();
    let o = rect(-15.05, -15.05, 15.05, 15.05);
    body(
        &mut b,
        Layer::Mechanical(3),
        Side::Top,
        BodyModel::Extruded,
        o,
    );
    let p = shot(&b.build(), &style(), TOP);
    let peak = p.colours((60, 340), (60, 340)).into_iter().max().unwrap();
    for (got, want) in peak.into_iter().zip([62i32, 97, 46]) {
        assert!((got as i32 - want).abs() <= 5, "{peak:?}");
    }
}

/// Measured at 125 % display scaling: the period is 8 device pixels, the same at two zooms and on every body.
#[test]
fn the_hatch_is_constant_on_the_screen() {
    let board = one_body();
    for (zoom, ppp) in [(10.0, 1.0), (23.7, 1.0), (10.0, 1.25), (23.7, 1.25)] {
        let p = frame(&board, &style(), Some(TOP), &|_| true, zoom, ppp, None);
        assert_hatch(&p, [154, 0, 154], (80, 380), 150);
    }
}

#[test]
fn the_outline_has_the_measured_strength_at_every_transparency() {
    for (t, want) in [(0, 195), (10, 175), (50, 97)] {
        let p = shot(&one_body(), &look(false, true, t), TOP);
        // the left edge of the body, between the corners
        let edge = p.colours((49, 50), (100, 300));
        assert_eq!(edge.len(), 1, "a solid line: {edge:?}");
        let c = edge.into_iter().next().unwrap();
        assert!((c[0] as i32 - want).abs() <= 1 && c[1] == 0, "{t} %: {c:?}");
        assert_eq!(p.at(47, 200), BLACK);
        assert_eq!(p.at(52, 200), BLACK, "about one pixel wide");
        assert_eq!(p.st.see_through, usize::from(t > 0));
    }
}

#[test]
fn an_extruded_body_keeps_its_contour_and_a_turned_model_its_rectangle() {
    // an L: the notch (upper right quarter) stays empty
    let pt = |v: &[(f64, f64)]| Contour::from_points(v.iter().map(|p| Point::mm(p.0, p.1)));
    let mut b = builder();
    let ell = [
        (-15.0, -15.0),
        (15.0, -15.0),
        (15.0, 0.0),
        (0.0, 0.0),
        (0.0, 15.0),
        (-15.0, 15.0),
    ];
    body(&mut b, MECH1, Side::Top, BodyModel::Extruded, pt(&ell));
    let p = shot(&b.build(), &style(), TOP);
    assert_eq!(p.colours((203, 400), (0, 197)), [BLACK].into(), "the notch");
    assert_hatch(&p, [154, 0, 154], (60, 190), 100);
    assert_hatch(&p, [154, 0, 154], (60, 340), 300);
    // a model turned by 30°: its stored rectangle, turned; the hatch keeps its direction
    let (s, c) = 30f64.to_radians().sin_cos();
    let turned: Vec<(f64, f64)> = [(-12.0, -6.0), (12.0, -6.0), (12.0, 6.0), (-12.0, 6.0)]
        .iter()
        .map(|(x, y)| (x * c - y * s, x * s + y * c))
        .collect();
    let mut b = builder();
    let step = BodyModel::Step {
        model_id: "{M}".into(),
    };
    body(&mut b, MECH1, Side::Top, step, pt(&turned));
    let p = shot(&b.build(), &style(), TOP);
    assert_hatch(&p, [154, 0, 154], (150, 250), 200);
    // corner of the unturned rectangle: outside the turned one
    assert_eq!(p.colours((80, 95), (145, 160)), [BLACK].into());
}

/// Active Top Layer: the body lies under every track, the overlay and the pads.
#[test]
fn a_body_of_another_layer_lies_below_everything() {
    let p = shot(&stack(), &style(), TOP);
    for (y, c) in [(100, RED), (150, BLUE), (200, YELLOW), (250, MAGENTA)] {
        assert_eq!(p.colours((100, 300), (y - 8, y + 8)), [c].into(), "row {y}");
    }
    assert_eq!(p.colours((132, 168), (282, 318)), [RED].into(), "SMD pad");
    assert_eq!(
        p.colours((232, 245), (282, 318)),
        [GREY].into(),
        "through pad"
    );
    assert_hatch(&p, [154, 0, 154], (60, 340), 112);
}

/// Active Mechanical 1: the body is blended over the copper tracks, still under the track of its own layer, the
/// overlay and the pads.
#[test]
fn a_body_of_the_active_layer_is_blended_over_the_copper() {
    let p = shot(&stack(), &style(), MECH1);
    for (y, under, over) in [(100, RED, [255, 0, 154]), (150, BLUE, [154, 0, 255])] {
        let c = p.colours((100, 300), (y - 8, y + 8));
        assert!(c.contains(&under) && c.contains(&over), "row {y}: {c:?}");
        let cols = p.columns(y, (100, 300), over);
        assert!(cols.windows(2).all(|w| w[1] - w[0] == 8), "{cols:?}");
    }
    for (y, c) in [(200, YELLOW), (250, MAGENTA)] {
        assert_eq!(p.colours((100, 300), (y - 8, y + 8)), [c].into(), "row {y}");
    }
    assert_eq!(p.colours((132, 168), (282, 318)), [RED].into(), "SMD pad");
    assert_eq!(
        p.colours((232, 245), (282, 318)),
        [GREY].into(),
        "through pad"
    );
}

#[test]
fn layer_switch_hidden_and_draft() {
    let board = one_body();
    // the layer of the body off: nothing, whatever its projection side
    let off = |l: Layer| l != MECH1;
    let p = frame(&board, &style(), Some(TOP), &off, 10.0, 1.0, None);
    assert_eq!((p.st.bodies, p.st.hidden_kinds), (0, 0));
    assert_eq!(p.colours((0, 400), (0, 400)), [BLACK].into());
    // Object Visibility: hidden = not drawn
    let p = shot(&board, &look(true, false, 0), TOP);
    assert_eq!((p.st.bodies, p.st.hidden_kinds), (0, 1));
    assert_eq!(p.colours((0, 400), (0, 400)), [BLACK].into());
    // Draft = the outline alone
    let p = shot(&board, &look(false, true, 0), TOP);
    assert_eq!((p.st.bodies, p.st.hatched_bodies), (1, 0));
    assert_eq!(p.colours((52, 348), (52, 348)), [BLACK].into());
    assert_ne!(p.at(49, 200), BLACK);
}

/// A body projected to the bottom, a body of a part and a body on a copper layer look like a free top one, each in
/// the colour of its layer.
#[test]
fn side_owner_and_copper_layer_do_not_change_the_look() {
    let want = shot(&one_body(), &style(), TOP);
    let o = || rect(-15.05, -15.05, 15.05, 15.05);
    let mut b = builder();
    body(&mut b, MECH1, Side::Bottom, BodyModel::Extruded, o());
    assert!(shot(&b.build(), &style(), TOP).px == want.px, "bottom");
    let mut b = builder();
    let u1 = b.add_component("U1", "FP", Point::ORIGIN, 0.0, Side::Top);
    let id = b.add_body(
        Some(u1),
        MECH1,
        Side::Top,
        BodyModel::Extruded,
        Point::ORIGIN,
        [0.0; 3],
        0,
    );
    b.body_mut(id).unwrap().outline = o();
    assert!(shot(&b.build(), &style(), TOP).px == want.px, "of a part");
    let mut b = builder();
    body(&mut b, TOP, Side::Top, BodyModel::Extruded, o());
    let p = shot(&b.build(), &style(), TOP);
    assert_hatch(&p, [154, 0, 0], (60, 340), 120);
}

/// Mask mode draws every object in one grey – a body too: no layer colour is left. (The grey itself is this
/// program's mode, not a measured look of bodies.)
#[test]
fn a_masked_board_shows_the_body_without_its_layer_colour() {
    let g = egui::Color32::from_rgb(100, 100, 100);
    let p = frame(
        &one_body(),
        &style(),
        Some(TOP),
        &|_| true,
        10.0,
        1.0,
        Some(g),
    );
    assert_eq!(p.st.bodies, 1);
    let c = p.colours((0, 400), (0, 400));
    assert!(
        c.len() > 1 && c.iter().all(|c| c[0] == c[1] && c[1] == c[2]),
        "{c:?}"
    );
}

/// A layer that carries nothing but a body is offered in the layer tabs, else it could not be switched.
#[test]
fn the_layer_of_a_body_is_offered() {
    let mut b = builder();
    let layer = Layer::Mechanical(13);
    body(
        &mut b,
        layer,
        Side::Top,
        BodyModel::Extruded,
        rect(0.0, 0.0, 2.0, 2.0),
    );
    assert!(build_scene(&b.build()).present_layers().contains(&layer));
}

/// Zoomed far into a large body only the lines inside the window are laid out, and they stay in the window.
#[test]
fn the_hatch_is_cut_to_the_window() {
    let ring = [[-1e7, -1e7], [1e7, -1e7], [1e7, 1e7], [-1e7, 1e7]];
    let lines = tr_render::board_body::hatch(&ring, 3.0, [0.0, 0.0, 400.0, 300.0]);
    assert!((85..=88).contains(&lines.len()), "{}", lines.len());
    for p in lines.iter().flatten() {
        assert!(p[0] >= -1e-6 && p[0] <= 400.0 + 1e-6, "{p:?}");
        assert!(p[1] >= -1e-6 && p[1] <= 300.0 + 1e-6, "{p:?}");
    }
}
