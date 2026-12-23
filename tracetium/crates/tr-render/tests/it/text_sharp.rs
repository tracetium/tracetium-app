//! QUEUE Q-229 Ph3 (acceptance F): sheet text is sharp – the stem edge of "l" in Times 10 goes from < 20 % to > 80 %
//! ink within 1.5 device px at 0.819 and 4.0 px/mil, at pixels_per_point 1 and 2.
//!
//! What a GPU shows is rebuilt on the CPU from egui's own output: the frame's shapes are tessellated by the egui
//! context (as egui-wgpu gets them), the font atlas comes from the context's texture deltas, and every triangle is
//! filled per device pixel centre with a bilinear sample of the atlas (egui-wgpu's linear filter) and premultiplied
//! "over" blending. No GPU, no driver – the same pixels on every machine. Synthetic text, no private data.
use egui::epaint::{ClippedPrimitive, Primitive, Vertex};
use egui::{Context, LayerId, Pos2, Rect, TextureId};
use tr_model::sch::{Props, SchFont, SchId, SchKind, SchObject, Sheet};
use tr_model::units::{mil, Point, UNITS_PER_MIL};
use tr_render::sheet::sheet_shapes_culled_by;
use tr_render::view::View;

/// A Times New Roman 10 text frame (Left, no wrap) at (2000, 7000) mil holding `text`.
fn sheet_with(text: &str) -> (Sheet, Point) {
    let mut f = SchObject::new(SchId(1), SchKind::TextFrame);
    f.location = Point::new(mil(2000.0), mil(7000.0));
    f.corner = Some(Point::new(mil(3500.0), mil(7300.0)));
    f.text = text.into();
    f.font_id = 1;
    f.props.set("Alignment", "1");
    let sh = Sheet {
        file_name: "SHARP.SchDoc".into(),
        width: mil(11000.0),
        height: mil(8500.0),
        fonts: vec![SchFont {
            name: "Times New Roman".into(),
            size: 10,
            bold: false,
            italic: false,
            underline: false,
            rotation: 0,
        }],
        snap_grid: mil(100.0),
        visible_grid: mil(100.0),
        area_color: 0,
        border: false,
        objects: vec![SchObject::new(SchId(0), SchKind::Sheet), f],
        header: Props::default(),
        raw_header: None,
        additional: Vec::new(),
    };
    // the first line's baseline is 80 mil below the frame top; the stem middle of "l" ~ 0.33 em above it
    (sh, Point::new(mil(2000.0), mil(7300.0 - 80.0 + 30.0)))
}

/// Darkness of the device-pixel window `win` over white (1 − luminance): 0 = white paper, 1 = black ink.
struct Ink {
    w: usize,
    a: Vec<f32>,
}

impl Ink {
    fn at(&self, x: usize, y: usize) -> f32 {
        self.a[y * self.w + x]
    }
}

/// Bilinear sample (egui-wgpu: linear filter, clamp to edge) of the premultiplied RGBA of `img` at texel coords.
fn sample(img: &egui::ColorImage, u: f32, v: f32) -> [f32; 4] {
    let (w, h) = (img.size[0] as i64, img.size[1] as i64);
    let x = u * w as f32 - 0.5;
    let y = v * h as f32 - 0.5;
    let (x0, y0) = (x.floor(), y.floor());
    let (fx, fy) = (x - x0, y - y0);
    let px = |xi: i64, yi: i64| {
        let xi = xi.clamp(0, w - 1) as usize;
        let yi = yi.clamp(0, h - 1) as usize;
        img.pixels[yi * w as usize + xi]
            .to_array()
            .map(|c| c as f32 / 255.0)
    };
    let (x0, y0) = (x0 as i64, y0 as i64);
    let (a, b, c, d) = (
        px(x0, y0),
        px(x0 + 1, y0),
        px(x0, y0 + 1),
        px(x0 + 1, y0 + 1),
    );
    std::array::from_fn(|k| {
        (a[k] * (1.0 - fx) + b[k] * fx) * (1.0 - fy) + (c[k] * (1.0 - fx) + d[k] * fx) * fy
    })
}

/// Fill the tessellated `prims` into the device window `win` (min x, min y, w, h in device px).
fn rasterise(
    prims: &[ClippedPrimitive],
    atlas: &egui::ColorImage,
    ppp: f32,
    win: (i64, i64, usize, usize),
) -> Ink {
    let (wx, wy, w, h) = win;
    let mut rgb = vec![[1f32; 3]; w * h];
    for p in prims {
        let Primitive::Mesh(m) = &p.primitive else {
            continue;
        };
        if m.texture_id != TextureId::default() {
            continue;
        }
        let clip = p.clip_rect;
        for t in m.indices.chunks_exact(3) {
            let v: [&Vertex; 3] = [
                &m.vertices[t[0] as usize],
                &m.vertices[t[1] as usize],
                &m.vertices[t[2] as usize],
            ];
            let d: [Pos2; 3] = [v[0].pos * ppp, v[1].pos * ppp, v[2].pos * ppp];
            let area =
                (d[1].x - d[0].x) * (d[2].y - d[0].y) - (d[2].x - d[0].x) * (d[1].y - d[0].y);
            if area.abs() < 1e-9 {
                continue;
            }
            let minx = d.iter().map(|q| q.x).fold(f32::MAX, f32::min).floor() as i64;
            let maxx = d.iter().map(|q| q.x).fold(f32::MIN, f32::max).ceil() as i64;
            let miny = d.iter().map(|q| q.y).fold(f32::MAX, f32::min).floor() as i64;
            let maxy = d.iter().map(|q| q.y).fold(f32::MIN, f32::max).ceil() as i64;
            for py in miny.max(wy)..maxy.min(wy + h as i64) {
                for px in minx.max(wx)..maxx.min(wx + w as i64) {
                    let c = Pos2::new(px as f32 + 0.5, py as f32 + 0.5);
                    if !clip.contains(Pos2::new(c.x / ppp, c.y / ppp)) {
                        continue;
                    }
                    let e =
                        |a: Pos2, b: Pos2| (b.x - a.x) * (c.y - a.y) - (c.x - a.x) * (b.y - a.y);
                    let (l0, l1, l2) = (
                        e(d[1], d[2]) / area,
                        e(d[2], d[0]) / area,
                        e(d[0], d[1]) / area,
                    );
                    if l0 < 0.0 || l1 < 0.0 || l2 < 0.0 {
                        continue;
                    }
                    let uv =
                        v[0].uv.to_vec2() * l0 + v[1].uv.to_vec2() * l1 + v[2].uv.to_vec2() * l2;
                    let col: [f32; 4] = std::array::from_fn(|k| {
                        (v[0].color.to_array()[k] as f32 * l0
                            + v[1].color.to_array()[k] as f32 * l1
                            + v[2].color.to_array()[k] as f32 * l2)
                            / 255.0
                    });
                    let t = sample(atlas, uv.x, uv.y);
                    let src: [f32; 4] = std::array::from_fn(|k| col[k] * t[k]);
                    let k = ((py - wy) as usize) * w + (px - wx) as usize;
                    for c in 0..3 {
                        rgb[k][c] = src[c] + rgb[k][c] * (1.0 - src[3]);
                    }
                }
            }
        }
    }
    let a = rgb
        .iter()
        .map(|c| 1.0 - (0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2]))
        .collect();
    Ink { w, a }
}

/// The ink row through the stem middle of the first glyph of `text` drawn at `px_per_mil` and `ppp`, device px, from
/// 5 mil left of the frame edge to 30 mil right of it.
fn ink_row(text: &str, px_per_mil: f64, ppp: f32) -> Vec<f32> {
    let (sh, at) = sheet_with(text);
    let ctx = Context::default();
    tr_render::sheet_fonts::request_sheet(&sh);
    let mut atlas: Option<egui::ColorImage> = None;
    let mut row = Vec::new();
    for run in 0..3 {
        let mut raw = egui::RawInput::default();
        raw.viewports
            .entry(egui::ViewportId::ROOT)
            .or_default()
            .native_pixels_per_point = Some(ppp);
        let mut v_out = None;
        let mut doc_font = 0;
        let mut full = ctx.run_ui(raw, |ui| {
            let painter = ui.ctx().layer_painter(LayerId::background());
            let screen = Rect::from_min_max(Pos2::ZERO, Pos2::new(1600.0, 1000.0));
            let mut v = View::new(screen);
            v.scale = px_per_mil / UNITS_PER_MIL as f64;
            v.center = (at.x as f64, at.y as f64);
            let (shapes, st) = sheet_shapes_culled_by(&painter, &v, &sh, None);
            doc_font = st.doc_font;
            painter.extend(shapes);
            v_out = Some(v);
        });
        for (id, deltas) in &full.textures_delta.set {
            if *id != TextureId::default() {
                continue;
            }
            for delta in deltas.iter() {
                let egui::ImageData::Color(img) = &delta.image;
                match (delta.pos, atlas.as_mut()) {
                    (None, _) | (_, None) => atlas = Some(egui::ColorImage::clone(img)),
                    (Some([x0, y0]), Some(at)) => {
                        for y in 0..img.size[1] {
                            for x in 0..img.size[0] {
                                at.pixels[(y0 + y) * at.size[0] + x0 + x] =
                                    img.pixels[y * img.size[0] + x];
                            }
                        }
                    }
                }
            }
        }
        full.textures_delta.clear();
        tr_render::sheet_fonts::install_pending(&ctx);
        if run < 2 {
            continue;
        }
        assert_eq!(full.pixels_per_point, ppp);
        assert!(doc_font > 0, "the document face (bundled serif) is drawn");
        let prims = ctx.tessellate(std::mem::take(&mut full.shapes), full.pixels_per_point);
        let v = v_out.unwrap();
        let a = v.to_screen(Point::new(at.x - mil(5.0), at.y)) * ppp;
        let b = v.to_screen(Point::new(at.x + mil(30.0), at.y)) * ppp;
        let (x0, x1, y) = (a.x.floor() as i64, b.x.ceil() as i64, a.y.floor() as i64);
        let ink = rasterise(
            &prims,
            atlas.as_ref().expect("font atlas"),
            ppp,
            (x0, y, (x1 - x0) as usize, 1),
        );
        row = (0..ink.w).map(|x| ink.at(x, 0)).collect();
    }
    row
}

/// Width (device px) of the first rising ink edge from < 20 % to > 80 % along `row`, linearly interpolated.
fn edge_width(row: &[f32]) -> Option<f32> {
    let peak = row.iter().cloned().fold(0.0, f32::max);
    assert!(peak > 0.9, "the stem reaches full ink: peak {peak}");
    let cross = |lvl: f32| {
        (1..row.len()).find_map(|i| {
            let (a, b) = (row[i - 1], row[i]);
            (a < lvl && b >= lvl).then(|| (i - 1) as f32 + (lvl - a) / (b - a))
        })
    };
    Some(cross(0.8)? - cross(0.2)?)
}

/// F: the stem edge of "l" is at most 1.5 device px wide at 0.819 and 4.0 px/mil, pixels_per_point 1 and 2.
#[test]
fn stem_edge_of_l_is_sharp_at_both_zooms_and_densities() {
    let mut report = Vec::new();
    for s in [0.25, 0.427, 0.819, 1.2, 2.0, 4.0] {
        for ppp in [1.0f32, 2.0] {
            let row = ink_row("l", s, ppp);
            let w =
                edge_width(&row).unwrap_or_else(|| panic!("a rising edge at {s} {ppp}: {row:?}"));
            report.push((s, ppp, w));
        }
    }
    eprintln!("stem edge width (device px): {report:?}");
    for (s, ppp, w) in &report {
        if [0.819, 4.0].contains(s) {
            assert!(
                *w <= 1.5,
                "stem edge {w} px at {s} px/mil, ppp {ppp}: {report:?}"
            );
        }
    }
}
