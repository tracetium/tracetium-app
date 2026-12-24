//! QUEUE Q-225 phase 3 (D-111): PNG tiles of the schematic sheets for `tracetium --export-design` – no window, no GPU.
//!
//! The pixels come from the same sheet painter the window and the Smart PDF use ([`tr_render::sheet::sheet_shapes`],
//! with the file's own colours like every output): the shapes are tessellated by egui exactly as for the screen and
//! the triangles are filled here on the CPU (premultiplied alpha, egui's own anti-aliasing feather, the font atlas
//! and the sheet images sampled from the textures egui hands out). Nothing is drawn a second way.
//!
//! A sheet is rendered at [`TILE_DPI`] and cut into tiles of at most [`TILE_PX`] × [`TILE_PX`] pixels, row by row
//! from the sheet's top-left corner; every tile records the sheet area it shows in mil (sheet origin bottom-left,
//! Y up – the coordinates of `design.json`).

use egui::epaint::{ClippedShape, Primitive, Vertex};
use egui::{ColorImage, Pos2, Rect, TextureId};
use image::ImageEncoder;
use std::collections::HashMap;
use std::path::Path;

use tr_model::sch::Sheet;
use tr_model::units::{to_mil, Point, Rect as WRect, UNITS_PER_INCH};
use tr_render::View;

/// Pixels per inch of the sheet tiles.
pub const TILE_DPI: f64 = 150.0;
/// Largest tile edge in pixels.
pub const TILE_PX: u32 = 1024;
/// Most tiles of one sheet (a sheet larger than this at [`TILE_DPI`] is an error, never a silent cut).
pub const MAX_TILES: u32 = 256;

/// One written tile: file name (relative to the export folder), grid position and the sheet area it shows.
#[derive(Debug, Clone, PartialEq)]
pub struct Tile {
    pub file: String,
    pub row: u32,
    pub col: u32,
    pub width_px: u32,
    pub height_px: u32,
    /// Sheet area of the tile in mil: left, bottom, right, top (sheet origin bottom-left, Y up).
    pub mil: [f64; 4],
}

/// A texture as egui handed it out: premultiplied pixels and its filter.
struct Tex {
    img: ColorImage,
    nearest: bool,
}

/// The textures of one headless context (font atlas, …) kept up to date from every frame's `textures_delta`.
#[derive(Default)]
struct Textures(HashMap<TextureId, Tex>);

impl Textures {
    fn apply(&mut self, delta: &egui::TexturesDelta) {
        for (id, d) in delta
            .set
            .iter()
            .flat_map(|(id, l)| l.iter().map(move |d| (id, d)))
        {
            let egui::ImageData::Color(src) = &d.image;
            let nearest = d.options.magnification == egui::TextureFilter::Nearest;
            match d.pos {
                None => {
                    self.0.insert(
                        *id,
                        Tex {
                            img: (**src).clone(),
                            nearest,
                        },
                    );
                }
                Some([x0, y0]) => {
                    if let Some(t) = self.0.get_mut(id) {
                        let w = t.img.size[0];
                        for y in 0..src.size[1] {
                            for x in 0..src.size[0] {
                                if x0 + x < w && y0 + y < t.img.size[1] {
                                    t.img.pixels[(y0 + y) * w + x0 + x] =
                                        src.pixels[y * src.size[0] + x];
                                }
                            }
                        }
                    }
                }
            }
        }
        for id in &delta.free {
            self.0.remove(id);
        }
    }
}

/// A texture to sample from: egui's own, or an embedded sheet image registered for outputs.
enum Sampler<'a> {
    Egui(&'a Tex),
    /// Straight RGBA rows from the top (premultiplied while sampling); always nearest ("no smoothing", Q-228).
    Image(&'a tr_render::sheet::ImagePixels),
    /// No texture known: the vertex colour alone.
    White,
}

impl Sampler<'_> {
    /// Premultiplied RGBA at `uv` (0..1) as f32 0..255.
    fn sample(&self, u: f32, v: f32) -> [f32; 4] {
        match self {
            Sampler::White => [255.0; 4],
            Sampler::Image(px) => {
                let x = ((u * px.w as f32).floor() as i64).clamp(0, px.w as i64 - 1) as usize;
                let y = ((v * px.h as f32).floor() as i64).clamp(0, px.h as i64 - 1) as usize;
                let i = (y * px.w as usize + x) * 4;
                let a = f32::from(px.rgba[i + 3]);
                let k = a / 255.0;
                [
                    f32::from(px.rgba[i]) * k,
                    f32::from(px.rgba[i + 1]) * k,
                    f32::from(px.rgba[i + 2]) * k,
                    a,
                ]
            }
            Sampler::Egui(t) => {
                let (w, h) = (t.img.size[0], t.img.size[1]);
                if w == 0 || h == 0 {
                    return [255.0; 4];
                }
                let at = |x: i64, y: i64| -> [f32; 4] {
                    let x = x.clamp(0, w as i64 - 1) as usize;
                    let y = y.clamp(0, h as i64 - 1) as usize;
                    let c = t.img.pixels[y * w + x];
                    [
                        f32::from(c.r()),
                        f32::from(c.g()),
                        f32::from(c.b()),
                        f32::from(c.a()),
                    ]
                };
                let (fx, fy) = (u * w as f32 - 0.5, v * h as f32 - 0.5);
                if t.nearest {
                    return at((fx + 0.5).floor() as i64, (fy + 0.5).floor() as i64);
                }
                let (x0, y0) = (fx.floor(), fy.floor());
                let (tx, ty) = (fx - x0, fy - y0);
                let (x0, y0) = (x0 as i64, y0 as i64);
                let (a, b, c, d) = (
                    at(x0, y0),
                    at(x0 + 1, y0),
                    at(x0, y0 + 1),
                    at(x0 + 1, y0 + 1),
                );
                let mut o = [0.0; 4];
                for k in 0..4 {
                    let top = a[k] + (b[k] - a[k]) * tx;
                    let bot = c[k] + (d[k] - c[k]) * tx;
                    o[k] = top + (bot - top) * ty;
                }
                o
            }
        }
    }
}

/// Premultiplied RGBA canvas (f32 0..255 per channel) of one tile.
struct Canvas {
    w: usize,
    h: usize,
    px: Vec<[f32; 4]>,
}

impl Canvas {
    fn new(w: u32, h: u32) -> Canvas {
        // an output has no window behind it: start opaque white (the sheet's own paper colour is drawn over it)
        Canvas {
            w: w as usize,
            h: h as usize,
            px: vec![[255.0; 4]; w as usize * h as usize],
        }
    }

    /// Fill one triangle (top-left fill rule, so neighbouring triangles never blend a pixel twice).
    fn triangle(&mut self, v: [&Vertex; 3], clip: Rect, tex: &Sampler<'_>) {
        let p = v.map(|v| v.pos);
        let area = (p[1].x - p[0].x) * (p[2].y - p[0].y) - (p[1].y - p[0].y) * (p[2].x - p[0].x);
        if area.abs() < 1e-12 || !area.is_finite() {
            return;
        }
        // clockwise on screen (Y down) = counter-clockwise in a Y-up frame: make every triangle the same way round
        let (v, p) = if area < 0.0 {
            ([v[0], v[2], v[1]], [p[0], p[2], p[1]])
        } else {
            (v, p)
        };
        let area = area.abs();
        let lo_x = p
            .iter()
            .map(|q| q.x)
            .fold(f32::MAX, f32::min)
            .max(clip.min.x);
        let hi_x = p
            .iter()
            .map(|q| q.x)
            .fold(f32::MIN, f32::max)
            .min(clip.max.x);
        let lo_y = p
            .iter()
            .map(|q| q.y)
            .fold(f32::MAX, f32::min)
            .max(clip.min.y);
        let hi_y = p
            .iter()
            .map(|q| q.y)
            .fold(f32::MIN, f32::max)
            .min(clip.max.y);
        if lo_x >= hi_x || lo_y >= hi_y {
            return;
        }
        let x0 = (lo_x - 0.5).floor().max(0.0) as usize;
        let y0 = (lo_y - 0.5).floor().max(0.0) as usize;
        let x1 = ((hi_x - 0.5).ceil().max(0.0) as usize).min(self.w.saturating_sub(1));
        let y1 = ((hi_y - 0.5).ceil().max(0.0) as usize).min(self.h.saturating_sub(1));
        // edge i is opposite vertex i: e(q) = cross(p[j] - p[k], q - p[k]) with (j, k) the other two in order
        let edge =
            |a: Pos2, b: Pos2, q: Pos2| (b.x - a.x) * (q.y - a.y) - (b.y - a.y) * (q.x - a.x);
        let pairs = [(p[1], p[2]), (p[2], p[0]), (p[0], p[1])];
        // top-left rule for a positive-area (screen Y down) triangle: a top edge is horizontal going left to right
        // in this winding, a left edge goes upwards
        let top_left = pairs.map(|(a, b)| {
            let (dx, dy) = (b.x - a.x, b.y - a.y);
            (dy == 0.0 && dx > 0.0) || dy < 0.0
        });
        let col = v.map(|v| {
            let c = v.color;
            [
                f32::from(c.r()),
                f32::from(c.g()),
                f32::from(c.b()),
                f32::from(c.a()),
            ]
        });
        for y in y0..=y1 {
            let cy = y as f32 + 0.5;
            if cy < clip.min.y || cy >= clip.max.y {
                continue;
            }
            for x in x0..=x1 {
                let cx = x as f32 + 0.5;
                if cx < clip.min.x || cx >= clip.max.x {
                    continue;
                }
                let q = Pos2::new(cx, cy);
                let mut w = [0.0f32; 3];
                let mut inside = true;
                for i in 0..3 {
                    w[i] = edge(pairs[i].0, pairs[i].1, q);
                    if w[i] < 0.0 || (w[i] == 0.0 && !top_left[i]) {
                        inside = false;
                        break;
                    }
                }
                if !inside {
                    continue;
                }
                let (b0, b1, b2) = (w[0] / area, w[1] / area, w[2] / area);
                let u = b0 * v[0].uv.x + b1 * v[1].uv.x + b2 * v[2].uv.x;
                let t = b0 * v[0].uv.y + b1 * v[1].uv.y + b2 * v[2].uv.y;
                let s = tex.sample(u, t);
                let d = &mut self.px[y * self.w + x];
                let mut src = [0.0f32; 4];
                for k in 0..4 {
                    let c = b0 * col[0][k] + b1 * col[1][k] + b2 * col[2][k];
                    src[k] = c * s[k] / 255.0;
                }
                let keep = 1.0 - src[3] / 255.0;
                for k in 0..4 {
                    d[k] = src[k] + d[k] * keep;
                }
            }
        }
    }

    fn png(&self) -> Result<Vec<u8>, String> {
        let mut raw = Vec::with_capacity(self.w * self.h * 3);
        for p in &self.px {
            // opaque white underneath: the premultiplied colour over white
            let keep = 255.0 - p[3];
            for c in &p[..3] {
                raw.push((c + keep).round().clamp(0.0, 255.0) as u8);
            }
        }
        let mut png = Vec::new();
        image::codecs::png::PngEncoder::new(&mut png)
            .write_image(
                &raw,
                self.w as u32,
                self.h as u32,
                image::ExtendedColorType::Rgb8,
            )
            .map_err(|e| format!("PNG encoding failed: {e}"))?;
        Ok(png)
    }
}

/// Tile grid of a sheet at [`TILE_DPI`]: (sheet width px, height px, columns, rows).
pub fn grid(sheet: &Sheet) -> (u32, u32, u32, u32) {
    grid_of(sheet.width, sheet.height)
}

fn grid_of(width: tr_model::units::Coord, height: tr_model::units::Coord) -> (u32, u32, u32, u32) {
    let scale = TILE_DPI / UNITS_PER_INCH as f64;
    let w = ((width.max(1) as f64 * scale).ceil() as u32).max(1);
    let h = ((height.max(1) as f64 * scale).ceil() as u32).max(1);
    (w, h, w.div_ceil(TILE_PX), h.div_ceil(TILE_PX))
}

/// A headless renderer of sheet tiles (one egui context for every sheet of an export, so fonts are bound once).
pub struct TileRenderer {
    ctx: egui::Context,
    tex: Textures,
}

impl Default for TileRenderer {
    fn default() -> Self {
        Self::new()
    }
}

impl TileRenderer {
    pub fn new() -> TileRenderer {
        TileRenderer {
            ctx: egui::Context::default(),
            tex: Textures::default(),
        }
    }

    /// The tessellated shapes of `sheet` in `view` (one frame of the bare context). `document` = the file's own
    /// colours (outputs); otherwise the palette the window uses now, over `bg` when given (the window's canvas colour).
    fn frame(
        &mut self,
        sheet: &Sheet,
        view: &View,
        document: bool,
        bg: Option<egui::Color32>,
    ) -> Vec<egui::ClippedPrimitive> {
        let mut shapes = Vec::new();
        let mut full = self.ctx.run_ui(egui::RawInput::default(), |ui| {
            let painter = ui.ctx().layer_painter(egui::LayerId::background());
            // this context does not know the window's textures: the images are painted from their pixels
            let paint = || {
                tr_render::sheet::with_image_pixels(|| {
                    tr_render::sheet::sheet_shapes(&painter, view, sheet).0
                })
            };
            shapes = if document {
                tr_render::palette::with_document_colours(paint)
            } else {
                paint()
            };
        });
        if let Some(bg) = bg {
            shapes.insert(0, egui::Shape::rect_filled(view.screen, 0.0, bg));
        }
        self.tex.apply(&full.textures_delta);
        // applied to the CPU copy above; there is no GPU to hand them to
        full.textures_delta.clear();
        let clip = view.screen;
        let clipped = shapes
            .into_iter()
            .map(|shape| ClippedShape {
                clip_rect: clip,
                shape,
            })
            .collect();
        self.ctx.tessellate(clipped, 1.0)
    }

    /// Bind the sheet's document fonts in this context: request, paint once with `warm`, bind (at most 3 rounds), so
    /// every later frame is laid out with the bound faces.
    fn warm_fonts(&mut self, sheet: &Sheet, warm: &View, document: bool) {
        tr_render::sheet_fonts::request_sheet(sheet);
        for _ in 0..3 {
            let _ = self.frame(sheet, warm, document, None);
            if tr_render::sheet_fonts::install_pending(&self.ctx) == 0 {
                break;
            }
        }
    }

    /// Fill a canvas of `view.screen`'s size (screen at the origin, one pixel per point) with `sheet`.
    fn draw(
        &mut self,
        sheet: &Sheet,
        view: &View,
        document: bool,
        bg: Option<egui::Color32>,
    ) -> Canvas {
        let (tw, th) = (
            view.screen.width().round().max(1.0) as u32,
            view.screen.height().round().max(1.0) as u32,
        );
        let prims = self.frame(sheet, view, document, bg);
        let mut canvas = Canvas::new(tw, th);
        for p in &prims {
            let Primitive::Mesh(m) = &p.primitive else {
                continue;
            };
            let img = tr_render::sheet::output_image(m.texture_id);
            let sampler = match (self.tex.0.get(&m.texture_id), &img) {
                (Some(t), _) => Sampler::Egui(t),
                (None, Some(px)) => Sampler::Image(px),
                (None, None) => Sampler::White,
            };
            let clip = p.clip_rect.intersect(view.screen);
            for t in m.indices.chunks_exact(3) {
                let (Some(a), Some(b), Some(d)) = (
                    m.vertices.get(t[0] as usize),
                    m.vertices.get(t[1] as usize),
                    m.vertices.get(t[2] as usize),
                ) else {
                    continue;
                };
                canvas.triangle([a, b, d], clip, &sampler);
            }
        }
        canvas
    }

    /// Q-378: `get_image` of a sheet larger than the window shows it – the area of the window's `view`, drawn again
    /// off-screen `width` pixels wide by the same sheet painter, in the window's palette on the window's canvas colour
    /// (selection marks and overlays are not part of it). Returns the PNG, its height and the view it was drawn in.
    pub fn sheet_picture(
        &mut self,
        sheet: &Sheet,
        view: &View,
        width: u32,
    ) -> Result<(Vec<u8>, u32, View), String> {
        let sw = f64::from(view.screen.width());
        if sw < 1.0 || view.screen.height() < 1.0 {
            return Err("the document's canvas is not visible in the window".into());
        }
        let k = f64::from(width) / sw;
        let height = ((f64::from(view.screen.height()) * k).round() as u32).max(1);
        let big = View {
            scale: view.scale * k,
            center: view.center,
            screen: Rect::from_min_size(Pos2::ZERO, egui::vec2(width as f32, height as f32)),
        };
        self.warm_fonts(sheet, &big, false);
        let canvas = self.draw(sheet, &big, false, Some(tr_render::palette::SCH_BG));
        Ok((canvas.png()?, height, big))
    }

    /// Render `sheet` as tiles into `folder`, named `<stem>-r<row>c<col>.png`; returns the tiles in row order.
    pub fn sheet_tiles(
        &mut self,
        sheet: &Sheet,
        folder: &Path,
        stem: &str,
    ) -> Result<Vec<Tile>, String> {
        let (w, h, cols, rows) = grid(sheet);
        if cols * rows > MAX_TILES {
            return Err(format!(
                "{stem}: sheet of {w} x {h} px at {TILE_DPI} dpi needs more than {MAX_TILES} tiles"
            ));
        }
        let scale = TILE_DPI / UNITS_PER_INCH as f64;
        // the sheet's document fonts: request, paint once, bind, so every tile is laid out with the bound faces
        let mut warm = View::new(Rect::from_min_size(
            Pos2::ZERO,
            egui::vec2(w.min(TILE_PX) as f32, h.min(TILE_PX) as f32),
        ));
        warm.fit(
            WRect::new(Point::ORIGIN, Point::new(sheet.width, sheet.height)),
            0.0,
        );
        self.warm_fonts(sheet, &warm, true);
        std::fs::create_dir_all(folder).map_err(|e| format!("{}: {e}", folder.display()))?;
        let mut out = Vec::new();
        for r in 0..rows {
            for c in 0..cols {
                let (x0, y0) = (c * TILE_PX, r * TILE_PX);
                let (tw, th) = ((w - x0).min(TILE_PX), (h - y0).min(TILE_PX));
                // world centre of the tile: x from the left edge, y from the sheet's top edge downwards
                let cx = (f64::from(x0) + f64::from(tw) / 2.0) / scale;
                let cy = sheet.height as f64 - (f64::from(y0) + f64::from(th) / 2.0) / scale;
                let view = View {
                    scale,
                    center: (cx, cy),
                    screen: Rect::from_min_size(Pos2::ZERO, egui::vec2(tw as f32, th as f32)),
                };
                let canvas = self.draw(sheet, &view, true, None);
                let file = format!("{stem}-r{}c{}.png", r + 1, c + 1);
                let path = folder.join(&file);
                std::fs::write(&path, canvas.png()?)
                    .map_err(|e| format!("{}: {e}", path.display()))?;
                let px_mil = |px: f64| to_mil((px / scale).round() as i64);
                let left = px_mil(f64::from(x0));
                let right = px_mil(f64::from(x0 + tw)).min(to_mil(sheet.width));
                let top = to_mil(sheet.height) - px_mil(f64::from(y0));
                let bottom = (to_mil(sheet.height) - px_mil(f64::from(y0 + th))).max(0.0);
                let r3 = |v: f64| (v * 1000.0).round() / 1000.0;
                out.push(Tile {
                    file,
                    row: r + 1,
                    col: c + 1,
                    width_px: tw,
                    height_px: th,
                    mil: [r3(left), r3(bottom), r3(right), r3(top)],
                });
            }
        }
        Ok(out)
    }
}

/// A file-name stem for a sheet document: its file name without the extension, characters outside
/// `[A-Za-z0-9._-]` replaced by `_`, prefixed with its 1-based position so two equal names never collide.
pub fn stem(index: usize, doc: &str) -> String {
    let name = doc.rsplit(['/', '\\']).next().unwrap_or(doc);
    let base = name.rsplit_once('.').map_or(name, |(b, _)| b);
    let clean: String = base
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-') {
                c
            } else {
                '_'
            }
        })
        .collect();
    format!("{:02}-{clean}", index + 1)
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::Color32;

    fn vtx(x: f32, y: f32, c: Color32) -> Vertex {
        Vertex {
            pos: Pos2::new(x, y),
            uv: egui::epaint::WHITE_UV,
            color: c,
        }
    }

    #[test]
    fn two_triangles_of_a_square_cover_each_pixel_once() {
        let mut cv = Canvas::new(8, 8);
        let half = Color32::from_rgba_premultiplied(0, 0, 0, 128);
        let (a, b, c, d) = (
            vtx(2.0, 2.0, half),
            vtx(6.0, 2.0, half),
            vtx(6.0, 6.0, half),
            vtx(2.0, 6.0, half),
        );
        let clip = Rect::from_min_size(Pos2::ZERO, egui::vec2(8.0, 8.0));
        cv.triangle([&a, &b, &c], clip, &Sampler::White);
        cv.triangle([&a, &c, &d], clip, &Sampler::White);
        // every pixel of the 4 x 4 square blended exactly once (a double blend would leave 63.x)
        for y in 0..8 {
            for x in 0..8 {
                let p = cv.px[y * 8 + x];
                let inside = (2..6).contains(&x) && (2..6).contains(&y);
                let want = if inside {
                    255.0 * (1.0 - 128.0 / 255.0)
                } else {
                    255.0
                };
                assert!((p[0] - want).abs() < 0.01, "({x},{y}) {p:?}");
            }
        }
        let png = cv.png().unwrap();
        let img = image::load_from_memory(&png).unwrap().to_rgb8();
        assert_eq!(img.dimensions(), (8, 8));
        assert_eq!(img.get_pixel(0, 0).0, [255, 255, 255]);
        assert_eq!(img.get_pixel(3, 3).0, [127, 127, 127]);
    }

    #[test]
    fn the_clip_rectangle_is_honoured() {
        let mut cv = Canvas::new(8, 8);
        let k = Color32::BLACK;
        let (a, b, c) = (vtx(0.0, 0.0, k), vtx(16.0, 0.0, k), vtx(0.0, 16.0, k));
        let clip = Rect::from_min_max(Pos2::new(0.0, 0.0), Pos2::new(4.0, 8.0));
        cv.triangle([&a, &b, &c], clip, &Sampler::White);
        assert_eq!(cv.px[0][0], 0.0);
        assert_eq!(cv.px[3][0], 0.0);
        assert_eq!(cv.px[4][0], 255.0);
    }

    #[test]
    fn stems_are_safe_and_numbered() {
        assert_eq!(stem(0, "Sheet 1.SchDoc"), "01-Sheet_1");
        assert_eq!(stem(11, "sub/dir\\Pow(er).kicad_sch"), "12-Pow_er_");
    }

    #[test]
    fn an_a4_sheet_is_two_by_two_tiles() {
        let (w, h) = (
            tr_model::units::mil(11_500.0),
            tr_model::units::mil(7_600.0),
        );
        // 11.5 in x 7.6 in at 150 dpi = 1725 x 1140 px
        assert_eq!(grid_of(w, h), (1725, 1140, 2, 2));
        assert_eq!(grid_of(w / 2, h / 2), (863, 570, 1, 1));
    }
}
