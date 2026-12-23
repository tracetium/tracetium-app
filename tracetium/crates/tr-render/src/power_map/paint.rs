//! Painting of the power map: copper, hatch, arrows, via marks, scale.

use super::lookup::bounds;
use super::{MapMesh, PowerScene, ViaFlow, ViaMark};
use crate::board::{mask_grey, paint_mono, BoardScene};
use crate::palette::{PDN_INK_DARK, PDN_INK_LIGHT, PDN_SCALE};
use crate::view::View;
use egui::epaint::{Mesh, Vertex, WHITE_UV};
use egui::{Align2, Color32, FontId, Painter, Pos2, Rect, Shape, Stroke, StrokeKind, Vec2};
use tr_model::layer::Layer;

/// Smallest side of the screen cell that holds one arrow, in points (A1).
pub const ARROW_CELL: f32 = 40.0;
/// Arrows for less than this share of the full length are left out: their direction is mostly rounding noise.
const ARROW_LEAST: f64 = 0.02;
/// Mask level of the board under the map.
const DIM_LEVEL: f32 = 0.8;
/// Distance of the hatch lines along x, in points.
const HATCH_STEP: f64 = 8.0;
const HATCH_WIDTH: f32 = 1.2;
/// Radius of a via mark in points.
const VIA_RADIUS: f32 = 7.0;
const LABEL_FONT: f32 = 11.0;

/// What one call of [`paint_map`] drew.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct MapPaintStats {
    /// Triangles handed to the painter: those in the window and some around it.
    pub triangles: usize,
    /// Triangles above the limit in the window (hatched).
    pub hatched: usize,
    /// Current arrows.
    pub arrows: usize,
    /// Via marks.
    pub vias: usize,
}

/// A current arrow on the screen.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Arrow {
    /// Tail.
    pub from: Pos2,
    /// Head.
    pub to: Pos2,
}

/// World → screen in `f64`, exact enough for any zoom.
#[derive(Clone, Copy)]
struct Screen {
    x: f64,
    y: f64,
    scale: f64,
}

impl Screen {
    fn of(view: &View) -> Screen {
        let c = view.screen.center();
        Screen {
            x: f64::from(c.x) - view.center.0 * view.scale,
            y: f64::from(c.y) + view.center.1 * view.scale,
            scale: view.scale,
        }
    }
    fn at(&self, p: [f64; 2]) -> [f64; 2] {
        [self.x + p[0] * self.scale, self.y - p[1] * self.scale]
    }
    /// The window in world units: lower left and upper right corner.
    fn window(&self, r: Rect) -> ([f64; 2], [f64; 2]) {
        let world = |p: Pos2| {
            [
                (f64::from(p.x) - self.x) / self.scale,
                (self.y - f64::from(p.y)) / self.scale,
            ]
        };
        (world(r.left_bottom()), world(r.right_top()))
    }
    fn pos(&self, p: [f64; 2]) -> Pos2 {
        let [x, y] = self.at(p);
        Pos2::new(x as f32, y as f32)
    }
}

/// Corners of triangle `t` on the screen; `None` when it lies outside the window.
fn on_screen(m: &MapMesh, t: [u32; 3], s: &Screen, window: Rect) -> Option<[[f64; 2]; 3]> {
    let p = t.map(|i| s.at(m.pos[i as usize]));
    let (min, max) = bounds(&p);
    let inside = max[0] >= f64::from(window.left())
        && min[0] <= f64::from(window.right())
        && max[1] >= f64::from(window.top())
        && min[1] <= f64::from(window.bottom());
    inside.then_some(p)
}

impl PowerScene {
    /// The current arrows for a view (A1): at most one per screen cell of [`ARROW_CELL`] points or a little more, in
    /// the direction of the current, longer for a higher density. A cell shows the copper under its centre, or the
    /// copper nearest to it, so that a thin track keeps its arrows when the board is small.
    pub fn arrows(&self, view: &View) -> Vec<Arrow> {
        /// Candidate of a cell: place, density, squared distance to the centre (0 = the centre itself).
        type Best = Option<([f64; 2], [f64; 2], f64)>;
        let w = view.screen;
        let (nx, ny) = (
            (w.width() / ARROW_CELL).floor(),
            (w.height() / ARROW_CELL).floor(),
        );
        // also false for a window that is not a number
        let usable = nx >= 1.0 && ny >= 1.0 && self.arrow_full > 0.0;
        if !usable {
            return Vec::new();
        }
        let cell = [f64::from(w.width() / nx), f64::from(w.height() / ny)];
        let origin = [f64::from(w.left()), f64::from(w.top())];
        let n = [nx as usize, ny as usize];
        let s = Screen::of(view);
        let world = |q: [f64; 2]| [(q[0] - s.x) / s.scale, (s.y - q[1]) / s.scale];
        let mut best: Vec<Best> = Vec::with_capacity(n[0] * n[1]);
        for iy in 0..n[1] {
            for ix in 0..n[0] {
                let low = [
                    origin[0] + ix as f64 * cell[0],
                    origin[1] + iy as f64 * cell[1],
                ];
                let c = [low[0] + cell[0] / 2.0, low[1] + cell[1] / 2.0];
                let q = world(c);
                // the mesh drawn last is on top
                let under = self.meshes.iter().rev().find_map(|m| {
                    let t = m.lookup.at(&m.pos, &m.triangles, q)?;
                    Some((c, m.density[t], 0.0))
                });
                best.push(under.or_else(|| {
                    let (a, b) = (
                        world([low[0], low[1] + cell[1]]),
                        world([low[0] + cell[0], low[1]]),
                    );
                    self.meshes
                        .iter()
                        .rev()
                        .filter_map(|m| {
                            let (t, g, d) = m.lookup.nearest_in(&m.pos, &m.triangles, a, b)?;
                            Some((s.at(g), m.density[t], d * s.scale * s.scale))
                        })
                        .min_by(|a, b| a.2.total_cmp(&b.2))
                }));
            }
        }
        // copper beside a cell's centre often continues a neighbour's: no second arrow close to one that is there
        let close = (0.75 * cell[0].min(cell[1])).powi(2);
        for iy in 0..n[1] {
            for ix in 0..n[0] {
                let Some((at, _, d)) = best[iy * n[0] + ix] else {
                    continue;
                };
                let crowded = (iy.saturating_sub(1)..(iy + 2).min(n[1])).any(|y| {
                    (ix.saturating_sub(1)..(ix + 2).min(n[0])).any(|x| {
                        (x, y) != (ix, iy)
                            && best[y * n[0] + x].is_some_and(|(o, _, e)| {
                                e <= d && (o[0] - at[0]).powi(2) + (o[1] - at[1]).powi(2) < close
                            })
                    })
                });
                if crowded && d > 0.0 {
                    best[iy * n[0] + ix] = None;
                }
            }
        }
        let longest = cell[0].min(cell[1]) * 0.85;
        best.into_iter()
            .flatten()
            .filter_map(|(at, j, _)| {
                let size = j[0].hypot(j[1]);
                let share = (size / self.arrow_full).min(1.0);
                if share < ARROW_LEAST {
                    return None;
                }
                // never shorter than its own head
                let half = longest * (0.25 + 0.75 * share) / 2.0;
                let d = [j[0] / size * half, -j[1] / size * half];
                Some(Arrow {
                    from: Pos2::new((at[0] - d[0]) as f32, (at[1] - d[1]) as f32),
                    to: Pos2::new((at[0] + d[0]) as f32, (at[1] + d[1]) as f32),
                })
            })
            .collect()
    }
}

/// The dimmed board with the map over it (M2): only the analysed copper keeps a colour. `visible` and `current` are
/// those of the board view.
pub fn paint_board_with_map(
    painter: &Painter,
    view: &View,
    board: &BoardScene,
    visible: &dyn Fn(Layer) -> bool,
    current: Option<Layer>,
    map: &PowerScene,
    arrows: bool,
) -> MapPaintStats {
    paint_mono(painter, view, board, visible, current, mask_grey(DIM_LEVEL));
    paint_map(painter, view, map, arrows)
}

/// The map alone: copper, hatch above the limit, via marks and – with `arrows` – the current arrows.
pub fn paint_map(painter: &Painter, view: &View, map: &PowerScene, arrows: bool) -> MapPaintStats {
    let mut st = MapPaintStats::default();
    let s = Screen::of(view);
    let (low, high) = s.window(view.screen);
    for m in &map.meshes {
        let (mut copper, mut hatch) = (Mesh::default(), Mesh::default());
        for tile in m.tiles.iter().filter(|t| t.reaches(low, high)) {
            tile.add_to(&mut copper, |i| Vertex {
                pos: s.pos(m.pos[i]),
                uv: WHITE_UV,
                color: m.colors[i],
            });
            st.triangles += tile.len();
            for t in &tile.above_limit {
                let t = m.triangles[*t as usize];
                if let Some(p) = on_screen(m, t, &s, view.screen) {
                    st.hatched += 1;
                    let ink = ink_on(t.map(|i| m.colors[i as usize]));
                    hatch_triangle(&mut hatch, &p, &s, view.screen, ink);
                }
            }
        }
        for [a, b] in &m.limit_border {
            let (a, b) = (s.pos(*a), s.pos(*b));
            let near = view.screen.expand(2.0);
            if near.intersects(Rect::from_two_pos(a, b)) {
                line(&mut hatch, a, b, 1.5 * HATCH_WIDTH, PDN_INK_LIGHT);
            }
        }
        if !copper.indices.is_empty() {
            painter.add(Shape::mesh(copper));
        }
        if !hatch.indices.is_empty() {
            painter.add(Shape::mesh(hatch));
        }
    }
    if arrows {
        let list = map.arrows(view);
        st.arrows = list.len();
        for a in list {
            paint_arrow(painter, a);
        }
    }
    st.vias = paint_vias(painter, view, &s, &map.vias);
    st
}

/// The hatch colour that stands out on a triangle.
fn ink_on(corners: [Color32; 3]) -> Color32 {
    let light: u32 = corners
        .iter()
        .map(|c| 3 * u32::from(c.r()) + 6 * u32::from(c.g()) + u32::from(c.b()))
        .sum();
    if light > 3 * 10 * 125 {
        PDN_INK_DARK
    } else {
        PDN_INK_LIGHT
    }
}

/// A straight line as two triangles.
fn line(mesh: &mut Mesh, a: Pos2, b: Pos2, width: f32, color: Color32) {
    let d = b - a;
    if d.length_sq() <= f32::EPSILON {
        return;
    }
    let n = d.normalized().rot90() * (width / 2.0);
    let Ok(first) = u32::try_from(mesh.vertices.len()) else {
        return;
    };
    for p in [a + n, b + n, b - n, a - n] {
        mesh.colored_vertex(p, color);
    }
    mesh.add_triangle(first, first + 1, first + 2);
    mesh.add_triangle(first, first + 2, first + 3);
}

/// Diagonal lines clipped to a triangle. The lines `x + y = const` hang on the world origin, so the hatch of
/// neighbouring triangles joins and moves with the board.
fn hatch_triangle(mesh: &mut Mesh, p: &[[f64; 2]; 3], s: &Screen, window: Rect, ink: Color32) {
    let phase = (s.x + s.y).rem_euclid(HATCH_STEP);
    let sum = p.map(|q| q[0] + q[1]);
    let low = sum[0]
        .min(sum[1])
        .min(sum[2])
        .max(f64::from(window.left() + window.top()));
    let high = sum[0]
        .max(sum[1])
        .max(sum[2])
        .min(f64::from(window.right() + window.bottom()));
    let mut c = ((low - phase) / HATCH_STEP).ceil() * HATCH_STEP + phase;
    while c <= high {
        let mut ends = [[0.0; 2]; 2];
        let mut n = 0;
        for (a, b) in [(0, 1), (1, 2), (2, 0)] {
            // half-open, so that a line through a corner meets exactly two edges
            if (sum[a] <= c) != (sum[b] <= c) && n < 2 {
                let t = (c - sum[a]) / (sum[b] - sum[a]);
                ends[n] = [0, 1].map(|k| p[a][k] + (p[b][k] - p[a][k]) * t);
                n += 1;
            }
        }
        if n == 2 {
            let [a, b] = ends.map(|e| Pos2::new(e[0] as f32, e[1] as f32));
            line(mesh, a, b, HATCH_WIDTH, ink);
        }
        c += HATCH_STEP;
    }
}

fn paint_arrow(painter: &Painter, a: Arrow) {
    let d = (a.to - a.from).normalized();
    let head = 7.0_f32.min((a.to - a.from).length());
    let neck = a.to - d * head;
    let side = d.rot90() * (head * 0.45);
    let tip = vec![a.to, neck + side, neck - side];
    // a dark casing under a light core reads on every colour of the scale
    painter.line_segment([a.from, neck], Stroke::new(3.5, PDN_INK_DARK));
    painter.add(Shape::convex_polygon(
        tip.clone(),
        PDN_INK_DARK,
        Stroke::new(2.0, PDN_INK_DARK),
    ));
    painter.line_segment([a.from, neck], Stroke::new(1.5, PDN_INK_LIGHT));
    painter.add(Shape::convex_polygon(tip, PDN_INK_LIGHT, Stroke::NONE));
}

/// Space already taken by marks and labels, in squares of 4 points.
struct Taken {
    origin: Pos2,
    size: [usize; 2],
    used: Vec<bool>,
}

impl Taken {
    const SQUARE: f32 = 4.0;

    fn new(window: Rect) -> Taken {
        // float → integer casts saturate, a window is a few thousand points at most
        let size = [window.width(), window.height()]
            .map(|v| (v / Self::SQUARE).ceil().clamp(0.0, 10_000.0) as usize);
        Taken {
            origin: window.min,
            size,
            used: vec![false; size[0] * size[1]],
        }
    }

    /// Takes the space of `r` when it is free and inside the window.
    fn take(&mut self, r: Rect) -> bool {
        let a = (r.min - self.origin) / Self::SQUARE;
        let b = (r.max - self.origin) / Self::SQUARE;
        if a.x < 0.0 || a.y < 0.0 {
            return false;
        }
        let (x0, x1) = (a.x as usize, b.x as usize);
        let (y0, y1) = (a.y as usize, b.y as usize);
        if x1 >= self.size[0] || y1 >= self.size[1] {
            return false;
        }
        let w = self.size[0];
        let cells = || (y0..=y1).flat_map(move |y| (x0..=x1).map(move |x| y * w + x));
        if cells().any(|i| self.used[i]) {
            return false;
        }
        for i in cells() {
            self.used[i] = true;
        }
        true
    }
}

/// Via marks (A2): a triangle up or down in a disc, a second ring above the limit, the current beside it. Where they
/// would cover each other, vias above the limit and then those with more current win; zooming in shows the rest.
fn paint_vias(painter: &Painter, view: &View, s: &Screen, vias: &[ViaMark]) -> usize {
    let mut order: Vec<(&ViaMark, Pos2)> = vias
        .iter()
        .map(|v| (v, s.pos(v.at)))
        .filter(|(_, c)| view.screen.contains(*c))
        .collect();
    order.sort_by(|a, b| {
        (b.0.over.is_some().cmp(&a.0.over.is_some()))
            .then_with(|| b.0.current.total_cmp(&a.0.current))
            .then_with(|| a.0.id.cmp(&b.0.id))
    });
    let mut taken = Taken::new(view.screen);
    let mut drawn = Vec::new();
    for (v, c) in order {
        // a hole larger than the mark keeps the mark in its middle
        if taken.take(Rect::from_center_size(c, Vec2::splat(2.0 * VIA_RADIUS))) {
            drawn.push((v, c));
        }
    }
    for (v, c) in &drawn {
        let r = VIA_RADIUS;
        painter.circle(*c, r, PDN_INK_DARK, Stroke::new(1.5, PDN_INK_LIGHT));
        if v.over.is_some() {
            painter.circle_stroke(*c, r + 3.0, Stroke::new(1.5, PDN_INK_LIGHT));
        }
        let up = match v.flow {
            Some(ViaFlow::Up) => -1.0,
            Some(ViaFlow::Down) => 1.0,
            None => {
                painter.circle_filled(*c, 1.5, PDN_INK_LIGHT);
                continue;
            }
        };
        let tip = vec![
            *c + Vec2::new(0.0, up * 0.62 * r),
            *c + Vec2::new(-0.58 * r, -up * 0.38 * r),
            *c + Vec2::new(0.58 * r, -up * 0.38 * r),
        ];
        painter.add(Shape::convex_polygon(tip, PDN_INK_LIGHT, Stroke::NONE));
    }
    for (v, c) in &drawn {
        let text =
            painter.layout_no_wrap(v.label(), FontId::proportional(LABEL_FONT), PDN_INK_LIGHT);
        let size = text.size() + Vec2::new(6.0, 2.0);
        let gap = VIA_RADIUS + 5.0;
        // right of the mark, else left, above, below
        let places = [
            *c + Vec2::new(gap, -size.y / 2.0),
            *c + Vec2::new(-gap - size.x, -size.y / 2.0),
            *c + Vec2::new(-size.x / 2.0, -gap - size.y),
            *c + Vec2::new(-size.x / 2.0, gap),
        ];
        let place = places
            .iter()
            .map(|p| Rect::from_min_size(*p, size))
            .find(|r| taken.take(*r));
        if let Some(r) = place {
            painter.rect_filled(r, 3.0, PDN_INK_DARK.gamma_multiply(0.85));
            painter.galley(r.min + Vec2::new(3.0, 1.0), text, PDN_INK_LIGHT);
        }
    }
    drawn.len()
}

/// The colour scale in a corner of the board view (M3): title with unit, five labelled steps, meaning of the hatch.
/// Returns the space it takes.
pub fn paint_scale(painter: &Painter, window: Rect, corner: Align2, map: &PowerScene) -> Rect {
    const PAD: f32 = 10.0;
    const BAR: Vec2 = Vec2::new(16.0, 150.0);
    const SWATCH: Vec2 = Vec2::new(16.0, 12.0);
    let scale = &map.scale;
    let text = |s: String| {
        painter.layout_no_wrap(s, FontId::proportional(LABEL_FONT + 1.0), PDN_INK_LIGHT)
    };
    let title = text(format!("{} ({})", scale.title, scale.unit));
    let labels = scale.labels().map(text);
    let limit = scale.limit_text.clone().map(text);
    let line_h = title.size().y;
    let label_w = labels.iter().map(|l| l.size().x).fold(0.0, f32::max);
    let limit_w = limit.as_ref().map_or(0.0, |l| SWATCH.x + 8.0 + l.size().x);
    let size = Vec2::new(
        title.size().x.max(BAR.x + 12.0 + label_w).max(limit_w) + 2.0 * PAD,
        2.0 * PAD
            + line_h
            + 10.0
            + BAR.y
            + line_h / 2.0
            + if limit.is_some() { 8.0 + line_h } else { 0.0 },
    );
    let frame = corner.align_size_within_rect(size, window.shrink(PAD));
    painter.rect(
        frame,
        4.0,
        PDN_INK_DARK.gamma_multiply(0.88),
        Stroke::new(1.0, PDN_INK_LIGHT.gamma_multiply(0.25)),
        StrokeKind::Inside,
    );
    let at = frame.min + Vec2::splat(PAD);
    painter.galley(at, title, PDN_INK_LIGHT);

    let bar = Rect::from_min_size(at + Vec2::new(0.0, line_h + 10.0), BAR);
    let mut mesh = Mesh::default();
    let last = PDN_SCALE.len() - 1;
    for (i, (color, label)) in PDN_SCALE.iter().zip(labels).enumerate() {
        let y = bar.bottom() - bar.height() * i as f32 / last as f32;
        mesh.colored_vertex(Pos2::new(bar.left(), y), *color);
        mesh.colored_vertex(Pos2::new(bar.right(), y), *color);
        painter.line_segment(
            [
                Pos2::new(bar.right() + 2.0, y),
                Pos2::new(bar.right() + 7.0, y),
            ],
            Stroke::new(1.0, PDN_INK_LIGHT),
        );
        let p = Pos2::new(bar.right() + 12.0, y - label.size().y / 2.0);
        painter.galley(p, label, PDN_INK_LIGHT);
    }
    for i in (0..2 * last as u32).step_by(2) {
        mesh.add_triangle(i, i + 1, i + 2);
        mesh.add_triangle(i + 1, i + 3, i + 2);
    }
    painter.add(Shape::mesh(mesh));

    if let Some(limit) = limit {
        let row = bar.left_bottom() + Vec2::new(0.0, line_h / 2.0 + 8.0);
        let swatch = Rect::from_min_size(row + Vec2::new(0.0, (line_h - SWATCH.y) / 2.0), SWATCH);
        painter.rect(
            swatch,
            0.0,
            PDN_SCALE[last / 2],
            Stroke::new(1.0, PDN_INK_LIGHT),
            StrokeKind::Outside,
        );
        let mut hatch = Mesh::default();
        let c = [
            swatch.left_top(),
            swatch.right_top(),
            swatch.right_bottom(),
            swatch.left_bottom(),
        ]
        .map(|p| [f64::from(p.x), f64::from(p.y)]);
        let s = Screen {
            x: c[0][0],
            y: c[0][1],
            scale: 1.0,
        };
        let ink = ink_on([PDN_SCALE[last / 2]; 3]);
        for t in [[c[0], c[1], c[2]], [c[0], c[2], c[3]]] {
            hatch_triangle(&mut hatch, &t, &s, window, ink);
        }
        painter.add(Shape::mesh(hatch));
        painter.galley(row + Vec2::new(SWATCH.x + 8.0, 0.0), limit, PDN_INK_LIGHT);
    }
    frame
}
