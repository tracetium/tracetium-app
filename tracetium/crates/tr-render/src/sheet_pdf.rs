//! Schematic sheet → vector PDF page content (R4 Smart PDF): the shapes [`crate::sheet::sheet_shapes`] produces for an
//! off-screen view of the whole sheet are written as PDF path / text operators in millimetres (lines, polylines,
//! filled polygons, rectangles, circles, Helvetica text with rotation). The page is assembled by the caller (tr-out's
//! PDF writer, font resources `/F1` Helvetica, `/F2` Helvetica-Bold, `/F3` Helvetica-Oblique, `/F4`
//! Helvetica-BoldOblique; underlined sheet fonts get a line under each row – QUEUE Q-020). Text outside printable
//! ASCII becomes `?` (base-14 font). Text the view drew with the document's own face (QUEUE Q-055) is set with that
//! face embedded as a TrueType font (`/T<n>`, [`PdfPage::fonts`] / the caller's font list; Type0 / Identity-H glyph
//! ids `<…> Tj` with a ToUnicode map, so every character the face has – Czech diacritics too, QUEUE Q-379 – is kept; italic = the
//! upright face sheared like egui's slant), so its widths are the canvas widths.
//! Every text row starts at the galley's own glyph origin (baseline and line start exactly where the screen draws them);
//! text-frame lines cut by their ClipToRect frame arrive as [`crate::sheet::OutputClip`] and are written inside
//! `q <frame> re W n … Q` (QUEUE Q-229 ph4, RefEDA Kind 7 – only the lines that need it).
use crate::sheet::{sheet_shapes, PaintStats};
use crate::View;
use egui::{epaint, Color32, Painter, Pos2, Shape};
use std::fmt::Write;
use tr_model::sch::Sheet;
use tr_model::units::{Point, Rect as WRect};

/// Screen units per mm of the off-screen view (text below 2 screen units is skipped by the painter → ≥ 0.2 mm).
const SU_PER_MM: f64 = 10.0;

/// A PDF page: size in mm and its content stream (user space = mm after the initial `cm`).
#[derive(Debug, Clone)]
pub struct PdfPage {
    pub w_mm: f64,
    pub h_mm: f64,
    pub content: String,
    pub stats: PaintStats,
    /// Embedded fonts `/T1`, `/T2` … the content uses (for [`sheet_page`]; [`sheet_page_with`] fills the caller's
    /// list instead and leaves this empty).
    pub fonts: Vec<tr_out::pdf::PdfFont>,
    /// Raster pictures `/I1`, `/I2` … the content uses (for [`sheet_page`]; [`sheet_page_with`] fills the caller's
    /// [`PdfImages`] instead).
    pub images: Vec<tr_out::pdf::PdfImage>,
}

/// The raster pictures of a multi-page PDF (`/I<i+1>` = `list[i]`, shared by all pages as
/// `tr_out::pdf::write_pdf_resources` expects); one entry per registered image however often it is drawn.
#[derive(Debug, Default)]
pub struct PdfImages {
    ids: Vec<u64>,
    pub list: Vec<tr_out::pdf::PdfImage>,
}

impl PdfImages {
    /// Resource number (1-based) of the registered pixels `px`, added on first use.
    fn index(&mut self, px: &crate::sheet::ImagePixels) -> Option<usize> {
        if let Some(i) = self.ids.iter().position(|&i| i == px.id) {
            return Some(i + 1);
        }
        let im = tr_out::pdf::PdfImage::from_rgba(px.w, px.h, &px.rgba)?;
        self.ids.push(px.id);
        self.list.push(im);
        Some(self.list.len())
    }
}

/// Shear of egui's italic glyphs (x += SLANT × height above the baseline).
const SLANT: f64 = 0.25;

struct W<'a> {
    out: String,
    h_su: f64,
    fonts: &'a mut Vec<tr_out::pdf::PdfFont>,
    images: &'a mut PdfImages,
    /// Clip groups written (text-frame lines cut by their frame).
    clip_groups: usize,
}

impl W<'_> {
    fn x(&self, p: Pos2) -> f64 {
        p.x as f64 / SU_PER_MM
    }
    fn y(&self, p: Pos2) -> f64 {
        (self.h_su - p.y as f64) / SU_PER_MM
    }
    fn n(&mut self, v: f64) {
        let _ = write!(self.out, "{} ", (v * 1000.0).round() / 1000.0);
    }
    fn pt(&mut self, p: Pos2) {
        let (x, y) = (self.x(p), self.y(p));
        self.n(x);
        self.n(y);
    }
    fn rgb(&mut self, c: Color32, op: &str) {
        let f = |v: u8| (v as f64 / 255.0 * 1000.0).round() / 1000.0;
        let _ = writeln!(self.out, "{} {} {} {op}", f(c.r()), f(c.g()), f(c.b()));
    }
    fn width(&mut self, w: f32) {
        self.n((w as f64 / SU_PER_MM).max(0.05));
        self.out.push_str("w\n");
    }
    fn path(&mut self, pts: &[Pos2], closed: bool) {
        for (i, p) in pts.iter().enumerate() {
            self.pt(*p);
            self.out.push_str(if i == 0 { "m " } else { "l " });
        }
        if closed {
            self.out.push_str("h ");
        }
    }
    fn shape(&mut self, s: &Shape) {
        match s {
            Shape::Vec(v) => v.iter().for_each(|x| self.shape(x)),
            // an embedded sheet image (Q-228): the painter's output stand-in texture → image XObject in its box
            Shape::Mesh(m) => {
                let Some(px) = crate::sheet::output_image(m.texture_id) else {
                    return;
                };
                let Some(n) = self.images.index(&px) else {
                    return;
                };
                let r =
                    egui::Rect::from_points(&m.vertices.iter().map(|v| v.pos).collect::<Vec<_>>());
                if !r.is_positive() {
                    return;
                }
                self.out.push_str("q ");
                self.n(r.width() as f64 / SU_PER_MM);
                self.out.push_str("0 0 ");
                self.n(r.height() as f64 / SU_PER_MM);
                let (x, y) = (self.x(r.left_bottom()), self.y(r.left_bottom()));
                self.n(x);
                self.n(y);
                let _ = writeln!(self.out, "cm /I{n} Do Q");
            }
            // a text-frame line cut by its ClipToRect frame (QUEUE Q-229 ph4): the line as text inside a clip group
            Shape::Callback(cb) => {
                let Some(oc) = cb.callback.downcast_ref::<crate::sheet::OutputClip>() else {
                    return;
                };
                self.clip_groups += 1;
                self.out.push_str("q ");
                let (x, y) = (self.x(oc.clip.left_bottom()), self.y(oc.clip.left_bottom()));
                self.n(x);
                self.n(y);
                self.n(oc.clip.width() as f64 / SU_PER_MM);
                self.n(oc.clip.height() as f64 / SU_PER_MM);
                self.out.push_str("re W n\n");
                self.shape(&oc.shape);
                self.out.push_str("Q\n");
            }
            Shape::LineSegment { points, stroke } => {
                if stroke.color.a() > 0 {
                    self.rgb(stroke.color, "RG");
                    self.width(stroke.width);
                    self.path(points, false);
                    self.out.push_str("S\n");
                }
            }
            Shape::Path(p) => {
                if p.points.len() < 2 {
                    return;
                }
                if p.fill.a() > 0 && p.points.len() >= 3 {
                    self.rgb(p.fill, "rg");
                    self.path(&p.points, true);
                    self.out.push_str("f\n");
                }
                if let epaint::ColorMode::Solid(c) = p.stroke.color {
                    if c.a() > 0 && p.stroke.width > 0.0 {
                        self.rgb(c, "RG");
                        self.width(p.stroke.width);
                        self.path(&p.points, p.closed);
                        self.out.push_str("S\n");
                    }
                }
            }
            Shape::Rect(r) => {
                let q = [
                    r.rect.left_top(),
                    r.rect.right_top(),
                    r.rect.right_bottom(),
                    r.rect.left_bottom(),
                ];
                if r.fill.a() > 0 {
                    self.rgb(r.fill, "rg");
                    self.path(&q, true);
                    self.out.push_str("f\n");
                }
                if r.stroke.color.a() > 0 && r.stroke.width > 0.0 {
                    self.rgb(r.stroke.color, "RG");
                    self.width(r.stroke.width);
                    self.path(&q, true);
                    self.out.push_str("S\n");
                }
            }
            Shape::Circle(c) => {
                let n = 24;
                let pts: Vec<Pos2> = (0..n)
                    .map(|k| {
                        let t = k as f32 / n as f32 * std::f32::consts::TAU;
                        Pos2::new(
                            c.center.x + c.radius * t.cos(),
                            c.center.y + c.radius * t.sin(),
                        )
                    })
                    .collect();
                if c.fill.a() > 0 {
                    self.rgb(c.fill, "rg");
                    self.path(&pts, true);
                    self.out.push_str("f\n");
                }
                if c.stroke.color.a() > 0 && c.stroke.width > 0.0 {
                    self.rgb(c.stroke.color, "RG");
                    self.width(c.stroke.width);
                    self.path(&pts, true);
                    self.out.push_str("S\n");
                }
            }
            Shape::Text(t) => {
                let text = t.galley.text();
                if text.trim().is_empty() {
                    return;
                }
                let fmt = t.galley.job.sections.first().map(|s| &s.format);
                let size = fmt.map(|f| f.font_id.size).unwrap_or(10.0) as f64;
                let bold = fmt.is_some_and(|f| {
                    f.font_id.family == egui::FontFamily::Name(crate::sheet::BOLD_FAMILY.into())
                });
                let italic = fmt.is_some_and(|f| f.italics);
                let underline = fmt.map(|f| f.underline).unwrap_or(egui::Stroke::NONE);
                let embedded = fmt.and_then(|f| crate::sheet_fonts::pdf_font(&f.font_id.family));
                let mut font_i = None;
                let font: String = match (&embedded, bold, italic) {
                    (Some((_, pf)), _, _) => {
                        let i = match self.fonts.iter().position(|x| {
                            x.base_name == pf.base_name && std::sync::Arc::ptr_eq(&x.data, &pf.data)
                        }) {
                            Some(i) => i,
                            None => {
                                self.fonts.push(pf.clone());
                                self.fonts.len() - 1
                            }
                        };
                        font_i = Some(i);
                        format!("/T{} ", i + 1)
                    }
                    (None, false, false) => "/F1 ".into(),
                    (None, true, false) => "/F2 ".into(),
                    (None, false, true) => "/F3 ".into(),
                    (None, true, true) => "/F4 ".into(),
                };
                // the embedded face is upright: italic = the same shear as egui's slanted glyphs
                let shear = if embedded.is_some() && italic {
                    SLANT
                } else {
                    0.0
                };
                let col = t
                    .override_text_color
                    .or_else(|| t.galley.job.sections.first().map(|s| s.format.color))
                    .unwrap_or(t.fallback_color);
                // screen angle a (y down) = PDF angle −a (y up). Each row starts at the galley's own glyph origin
                // (row position + first glyph: x along the text, baseline below the galley top – the same point the
                // screen draws, QUEUE Q-229 ph4); a row without glyphs ≈ 0.8 × size below its top
                let a = -(t.angle as f64);
                let (sn, cs) = a.sin_cos();
                let rows: Vec<&str> = text.split('\n').collect();
                let same_rows = t.galley.rows.len() == rows.len();
                for (k, row) in rows.iter().enumerate() {
                    let row_i = k;
                    let origin = same_rows
                        .then(|| t.galley.rows.get(k))
                        .flatten()
                        .and_then(|r| {
                            r.row
                                .glyphs
                                .first()
                                .map(|g| ((r.pos.x + g.pos.x) as f64, (r.pos.y + g.pos.y) as f64))
                        });
                    let (along, down) = match origin {
                        Some((gx, gy)) => (gx / SU_PER_MM, gy / SU_PER_MM),
                        None => (0.0, size * (0.8 + 1.15 * k as f64) / SU_PER_MM),
                    };
                    let x0 = self.x(t.pos);
                    let y0 = self.y(t.pos);
                    // move "along" the text direction and "down" along the rotated text's −y axis
                    let (bx, by) = (x0 + along * cs + down * sn, y0 + along * sn - down * cs);
                    self.rgb(col, "rg");
                    self.out.push_str("BT ");
                    self.out.push_str(&font);
                    self.n(size / SU_PER_MM * 72.0 / 25.4);
                    self.out.push_str("Tf ");
                    // text matrix in mm user space scaled back to points for the font size above
                    let k = 25.4 / 72.0;
                    self.n(cs * k);
                    self.n(sn * k);
                    self.n((shear * cs - sn) * k);
                    self.n((shear * sn + cs) * k);
                    self.n(bx);
                    self.n(by);
                    self.out.push_str("Tm ");
                    if let Some(i) = font_i {
                        self.fonts[i].push_text(&mut self.out, row);
                        self.out.push_str(" Tj ET\n");
                    } else {
                        self.out.push('(');
                        for ch in row.chars() {
                            match ch {
                                '(' | ')' | '\\' => {
                                    self.out.push('\\');
                                    self.out.push(ch);
                                }
                                ' '..='~' => self.out.push(ch),
                                _ => self.out.push('?'),
                            }
                        }
                        self.out.push_str(") Tj ET\n");
                    }
                    // underline: from the row start along the text direction, a little below the baseline
                    if underline.width > 0.0 && !row.trim().is_empty() {
                        let w_mm = t
                            .galley
                            .rows
                            .get(row_i)
                            .filter(|_| t.galley.rows.len() == rows.len())
                            .map(|r| r.rect().width())
                            .unwrap_or(t.galley.size().x) as f64
                            / SU_PER_MM;
                        let d = size * 0.12 / SU_PER_MM;
                        let (ux, uy) = (bx + d * sn, by - d * cs);
                        self.rgb(col, "RG");
                        self.width(underline.width);
                        self.n(ux);
                        self.n(uy);
                        self.out.push_str("m ");
                        self.n(ux + w_mm * cs);
                        self.n(uy + w_mm * sn);
                        self.out.push_str("l S\n");
                    }
                }
            }
            _ => {}
        }
    }
}

/// One PDF page for a sheet (page = the sheet's own size). `painter` is used for text layout only; the embedded
/// fonts the page uses are in [`PdfPage::fonts`] (`/T1` = `fonts[0]` …).
pub fn sheet_page(painter: &Painter, sheet: &Sheet) -> PdfPage {
    let mut fonts = Vec::new();
    let mut images = PdfImages::default();
    let mut pg = sheet_page_with(painter, sheet, &mut fonts, &mut images);
    pg.fonts = fonts;
    pg.images = images.list;
    pg
}

/// [`sheet_page`] for a multi-page PDF: embedded fonts are looked up in / appended to `fonts` (shared by all pages,
/// `/T<i+1>` = `fonts[i]`, as `tr_out::pdf::write_pdf_resources` expects); sheet images likewise in `images`.
pub fn sheet_page_with(
    painter: &Painter,
    sheet: &Sheet,
    fonts: &mut Vec<tr_out::pdf::PdfFont>,
    images: &mut PdfImages,
) -> PdfPage {
    let (w_mm, h_mm) = (
        tr_model::units::to_mm(sheet.width).max(10.0),
        tr_model::units::to_mm(sheet.height).max(10.0),
    );
    let (ws, hs) = (w_mm * SU_PER_MM, h_mm * SU_PER_MM);
    let mut view = View::new(egui::Rect::from_min_size(
        Pos2::ZERO,
        egui::vec2(ws as f32, hs as f32),
    ));
    view.fit(
        WRect::new(Point::ORIGIN, Point::new(sheet.width, sheet.height)),
        0.0,
    );
    // an output keeps the file's colours whatever the screen palette is (brand slice 2b)
    let (shapes, stats) =
        crate::palette::with_document_colours(|| sheet_shapes(painter, &view, sheet));
    let mut w = W {
        out: String::with_capacity(shapes.len() * 64),
        h_su: hs,
        fonts,
        images,
        clip_groups: 0,
    };
    // mm user space
    let k = 72.0 / 25.4;
    let _ = writeln!(w.out, "{k:.6} 0 0 {k:.6} 0 0 cm 1 J 1 j");
    for s in &shapes {
        w.shape(s);
    }
    let mut stats = stats;
    stats.pdf_clip_groups = w.clip_groups;
    PdfPage {
        w_mm,
        h_mm,
        content: w.out,
        stats,
        fonts: Vec::new(),
        images: Vec::new(),
    }
}
