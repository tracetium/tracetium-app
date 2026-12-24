//! Sheet texts far zoomed in. egui puts every letter into the font texture at the size it is laid out at, and stops the
//! program when a letter is wider than that texture. Above [`largest`] a text is therefore laid out at that size and
//! its finished letters are enlarged: the place and the extent stay exact, only the edges get softer.
use egui::{FontId, Galley, Painter};
use std::sync::Arc;

/// Largest letter size (em) put into the font texture, in physical pixels: the text of a usual size is sharp up to
/// 4 px/mil on a screen with two pixels per point, and a hundred different letters still fit into 8192 x 8192 pixels.
const LARGEST_PX: f32 = 768.0;
/// Up to this part of the texture's width no letter has to be measured: none is as wide as 16 em.
const SURE: f32 = 1.0 / 16.0;

/// The largest size (points) `text` is laid out at in the context of `painter`; `font` gives a font size its face.
pub fn largest(painter: &Painter, text: &str, font: impl Fn(f32) -> FontId) -> f32 {
    const PROBE: f32 = 16.0;
    let ctx = painter.ctx();
    let side = ctx.input(|i| i.max_texture_side) as f32;
    // the widest letter takes at most half of the width: a slanted or accented one reaches past its own advance
    let widest = ctx.fonts_mut(|f| {
        let font = font(PROBE);
        text.chars()
            .map(|c| f.glyph_width(&font, c) / PROBE)
            .fold(1.0, f32::max)
    });
    (side / (2.0 * widest)).min(LARGEST_PX) / ctx.pixels_per_point().max(0.01)
}

/// Lays `text` out in the format `format` gives for a font size, so that it shows at `size` points.
pub fn layout(
    painter: &Painter,
    text: String,
    size: f32,
    format: impl Fn(f32) -> egui::TextFormat,
) -> Arc<Galley> {
    let ctx = painter.ctx();
    let sure = ctx.input(|i| i.max_texture_side) as f32 * SURE;
    let mut drawn = size;
    if size * ctx.pixels_per_point() > sure.min(LARGEST_PX) {
        drawn = size.min(largest(painter, &text, |px| format(px).font_id));
    }
    let galley = painter.layout_job(egui::text::LayoutJob::simple_format(text, format(drawn)));
    if drawn < size {
        enlarged(galley, size / drawn)
    } else {
        galley
    }
}

/// `galley` with everything `k` times as large, as if it had been laid out so.
fn enlarged(galley: Arc<Galley>, k: f32) -> Arc<Galley> {
    let mut shape = egui::epaint::TextShape::new(egui::Pos2::ZERO, galley, Default::default());
    // scales the rows and their meshes, but neither the glyph positions nor the format, which our painters read
    shape.transform(egui::emath::TSTransform::from_scaling(k));
    let g = Arc::make_mut(&mut shape.galley);
    for section in &mut Arc::make_mut(&mut g.job).sections {
        section.format.font_id.size *= k;
        section.format.underline.width *= k;
    }
    for glyph in g
        .rows
        .iter_mut()
        .flat_map(|r| &mut Arc::make_mut(&mut r.row).glyphs)
    {
        glyph.pos *= k;
        glyph.advance_width *= k;
        glyph.line_height *= k;
        glyph.font_ascent *= k;
        glyph.font_height *= k;
        glyph.font_face_ascent *= k;
        glyph.font_face_height *= k;
    }
    shape.galley
}
