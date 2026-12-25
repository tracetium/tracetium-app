//! A picture of painted shapes without a window or a graphics card: the shapes of a frame are cut into triangles by
//! egui and filled pixel by pixel. For the picture of a report (Compare Versions); the window itself never uses it.

use egui::epaint::{ClippedShape, Primitive, Vertex};
use egui::{Color32, Context, TextureId};
use std::sync::Arc;

/// Rows of straight (not premultiplied) RGBA pixels from the top.
#[derive(Debug, Clone, PartialEq)]
pub struct Picture {
    pub w: usize,
    pub h: usize,
    pub rgba: Vec<u8>,
}

/// Where the colours of a triangle come from.
enum Texture {
    /// The glyphs (and the white spot plain shapes use).
    Font(Arc<egui::ColorImage>),
    /// A picture embedded in the document.
    Image(Arc<crate::sheet::ImagePixels>),
}

impl Texture {
    /// The premultiplied colour at `uv`. Glyphs are read between their pixels, pictures at the nearest one.
    fn at(&self, u: f32, v: f32) -> [f32; 4] {
        match self {
            Texture::Font(img) => {
                let [w, h] = img.size;
                let (x, y) = (u * w as f32 - 0.5, v * h as f32 - 0.5);
                let (fx, fy) = (x - x.floor(), y - y.floor());
                let px = |dx: i64, dy: i64| {
                    let cx = (x.floor() as i64 + dx).clamp(0, w as i64 - 1) as usize;
                    let cy = (y.floor() as i64 + dy).clamp(0, h as i64 - 1) as usize;
                    let c = img.pixels.get(cy * w + cx).copied().unwrap_or_default();
                    c.to_array().map(f32::from)
                };
                let (a, b, c, d) = (px(0, 0), px(1, 0), px(0, 1), px(1, 1));
                std::array::from_fn(|i| {
                    let top = a[i] * (1.0 - fx) + b[i] * fx;
                    let low = c[i] * (1.0 - fx) + d[i] * fx;
                    (top * (1.0 - fy) + low * fy) / 255.0
                })
            }
            Texture::Image(img) => {
                let (w, h) = (img.w as usize, img.h as usize);
                let x = ((u * w as f32) as usize).min(w.saturating_sub(1));
                let y = ((v * h as f32) as usize).min(h.saturating_sub(1));
                let at = (y * w + x) * 4;
                let Some(p) = img.rgba.get(at..at + 4) else {
                    return [0.0; 4];
                };
                let [r, g, b, a] = [p[0], p[1], p[2], p[3]].map(|v| f32::from(v) / 255.0);
                [r * a, g * a, b * a, a]
            }
        }
    }
}

/// Paint `shapes` (in points from the top left corner) on a `w` × `h` pixel picture of the colour `ground`.
/// A picture shape is drawn when its pixels are registered for outputs ([`crate::sheet::output_image`]), else left
/// out, as are shapes the graphics card draws itself.
pub fn picture(
    ctx: &Context,
    shapes: Vec<ClippedShape>,
    [w, h]: [usize; 2],
    ground: Color32,
) -> Picture {
    let ppp = ctx.pixels_per_point();
    let meshes = ctx.tessellate(shapes, ppp);
    let font = Arc::new(ctx.fonts(|f| f.image()));
    let mut dst = vec![ground.to_array().map(f32::from); w * h];
    for p in &meshes {
        let Primitive::Mesh(m) = &p.primitive else {
            continue;
        };
        let tex = match m.texture_id {
            TextureId::Managed(0) => Texture::Font(font.clone()),
            id => match crate::sheet::output_image(id) {
                Some(px) => Texture::Image(px),
                None => continue,
            },
        };
        let edge = |v: f32, max: usize| (v * ppp).round().clamp(0.0, max as f32) as usize;
        let clip = [
            edge(p.clip_rect.min.x, w),
            edge(p.clip_rect.min.y, h),
            edge(p.clip_rect.max.x, w),
            edge(p.clip_rect.max.y, h),
        ];
        for t in m.indices.chunks_exact(3) {
            let corner = |i: usize| m.vertices.get(t[i] as usize);
            if let (Some(a), Some(b), Some(c)) = (corner(0), corner(1), corner(2)) {
                fill([a, b, c], ppp, clip, &tex, &mut dst, w);
            }
        }
    }
    let rgba = dst
        .iter()
        .flat_map(|c| {
            let share = (c[3] / 255.0).max(f32::EPSILON);
            let byte = |v: f32| v.round().clamp(0.0, 255.0) as u8;
            [c[0] / share, c[1] / share, c[2] / share, c[3]].map(byte)
        })
        .collect();
    Picture { w, h, rgba }
}

/// Fill one triangle. A pixel belongs to it when its centre does; a centre on an edge belongs to one of the two
/// triangles that share the edge, so see-through areas have no seams.
fn fill(
    mut t: [&Vertex; 3],
    ppp: f32,
    clip: [usize; 4],
    tex: &Texture,
    dst: &mut [[f32; 4]],
    w: usize,
) {
    let at = |v: &Vertex| (f64::from(v.pos.x * ppp), f64::from(v.pos.y * ppp));
    let cross = |a: (f64, f64), b: (f64, f64), p: (f64, f64)| {
        (b.0 - a.0) * (p.1 - a.1) - (b.1 - a.1) * (p.0 - a.0)
    };
    let mut area = cross(at(t[0]), at(t[1]), at(t[2]));
    if area < 0.0 {
        t.swap(1, 2);
        area = -area;
    }
    if !area.is_finite() || area <= 0.0 {
        return;
    }
    let [a, b, c] = t.map(at);
    // the first pixel whose centre can be inside, and the one after the last
    let span = |lo: f64, hi: f64, min: usize, max: usize| {
        let first = (lo - 0.5).ceil().max(min as f64).min(max as f64) as usize;
        let last = (hi - 0.5).floor().min(max as f64 - 1.0) + 1.0;
        first..last.max(first as f64) as usize
    };
    let low = |f: fn((f64, f64)) -> f64| f(a).min(f(b)).min(f(c));
    let high = |f: fn((f64, f64)) -> f64| f(a).max(f(b)).max(f(c));
    let xs = span(low(|p| p.0), high(|p| p.0), clip[0], clip[2]);
    let ys = span(low(|p| p.1), high(|p| p.1), clip[1], clip[3]);
    let owns = |p: (f64, f64), q: (f64, f64)| q.1 < p.1 || (q.1 == p.1 && q.0 > p.0);
    let own = [owns(b, c), owns(c, a), owns(a, b)];
    for y in ys {
        for x in xs.clone() {
            let p = (x as f64 + 0.5, y as f64 + 0.5);
            let e = [cross(b, c, p), cross(c, a, p), cross(a, b, p)];
            if (0..3).any(|i| e[i] < 0.0 || (e[i] == 0.0 && !own[i])) {
                continue;
            }
            let k = e.map(|v| (v / area) as f32);
            let mix = |f: &dyn Fn(&Vertex) -> f32| k[0] * f(t[0]) + k[1] * f(t[1]) + k[2] * f(t[2]);
            let texel = tex.at(mix(&|v| v.uv.x), mix(&|v| v.uv.y));
            let col: [f32; 4] =
                std::array::from_fn(|i| mix(&|v| f32::from(v.color.to_array()[i])) * texel[i]);
            let Some(d) = dst.get_mut(y * w + x) else {
                continue;
            };
            let left = 1.0 - col[3] / 255.0;
            *d = std::array::from_fn(|i| col[i] + d[i] * left);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{pos2, Mesh, Rect, Shape};

    fn paint(shapes: Vec<Shape>, clip: Rect) -> Picture {
        let ctx = Context::default();
        ctx.run_ui(Default::default(), |_| {})
            .textures_delta
            .clear();
        let shapes = shapes
            .into_iter()
            .map(|shape| ClippedShape {
                clip_rect: clip,
                shape,
            })
            .collect();
        picture(&ctx, shapes, [20, 10], Color32::BLACK)
    }

    fn square(col: Color32) -> Shape {
        let mut m = Mesh::default();
        m.add_colored_rect(Rect::from_min_max(pos2(2.0, 2.0), pos2(12.0, 8.0)), col);
        Shape::mesh(m)
    }

    #[test]
    fn a_square_of_two_triangles_covers_each_of_its_pixels_once() {
        let half = Color32::from_rgba_premultiplied(100, 0, 0, 128);
        let p = paint(vec![square(half)], Rect::EVERYTHING);
        let red = |x: usize, y: usize| p.rgba[(y * p.w + x) * 4];
        for y in 0..10 {
            for x in 0..20 {
                let inside = (2..12).contains(&x) && (2..8).contains(&y);
                // painted twice along the diagonal it would be brighter there
                assert_eq!(red(x, y), if inside { 100 } else { 0 }, "{x},{y}");
            }
        }
    }

    #[test]
    fn nothing_is_painted_outside_the_clip_rectangle_or_the_picture() {
        let clip = Rect::from_min_max(pos2(-50.0, 0.0), pos2(5.0, 400.0));
        let p = paint(vec![square(Color32::WHITE)], clip);
        let lit = p.rgba.chunks(4).filter(|c| c[0] > 0).count();
        assert_eq!(lit, 3 * 6);
    }
}
