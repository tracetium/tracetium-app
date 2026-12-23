//! The picture a tool returns: the document's canvas cut out of the window's own frame, as PNG in base64.
//! Nothing is drawn a second time – the assistant sees exactly the pixels the user sees.

use image::{imageops, ImageEncoder, RgbaImage};

/// Smallest / largest width (pixels) a caller may ask for.
pub const MIN_WIDTH: u32 = 400;
pub const MAX_WIDTH: u32 = 2000;

/// Standard base64 with padding.
pub fn base64(bytes: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for c in bytes.chunks(3) {
        let n = (u32::from(c[0]) << 16)
            | (u32::from(*c.get(1).unwrap_or(&0)) << 8)
            | u32::from(*c.get(2).unwrap_or(&0));
        out.push(T[(n >> 18) as usize & 63] as char);
        out.push(T[(n >> 12) as usize & 63] as char);
        out.push(if c.len() > 1 {
            T[(n >> 6) as usize & 63] as char
        } else {
            '='
        });
        out.push(if c.len() > 2 {
            T[n as usize & 63] as char
        } else {
            '='
        });
    }
    out
}

/// A cut-out of a frame.
pub struct Picture {
    pub png: Vec<u8>,
    pub width: u32,
    pub height: u32,
    /// Picture pixels per screen point (after cropping and scaling) – to convert positions.
    pub px_per_point: f32,
}

/// Cut `rect` (screen points) out of `frame` (`ppp` pixels per point), scale it down to at most `max_width` pixels
/// (never up) and encode it as PNG.
pub fn cut(
    frame: &egui::ColorImage,
    rect: egui::Rect,
    ppp: f32,
    max_width: u32,
) -> Result<Picture, String> {
    let (fw, fh) = (frame.size[0] as u32, frame.size[1] as u32);
    let px = |v: f32| (v * ppp).round().max(0.0) as u32;
    let (x0, y0) = (px(rect.min.x).min(fw), px(rect.min.y).min(fh));
    let (x1, y1) = (px(rect.max.x).min(fw), px(rect.max.y).min(fh));
    if x1 <= x0 + 8 || y1 <= y0 + 8 {
        return Err("the document's canvas is not visible in the window".into());
    }
    let full = RgbaImage::from_raw(fw, fh, frame.as_raw().to_vec())
        .ok_or("the window's frame has an unexpected size")?;
    let mut part = imageops::crop_imm(&full, x0, y0, x1 - x0, y1 - y0).to_image();
    let mut scale = 1.0f32;
    if part.width() > max_width {
        scale = max_width as f32 / part.width() as f32;
        let h = ((part.height() as f32 * scale).round() as u32).max(1);
        part = imageops::resize(&part, max_width, h, imageops::FilterType::Triangle);
    }
    // a frame is opaque; a stray alpha would only confuse viewers
    for p in part.pixels_mut() {
        p.0[3] = 255;
    }
    let mut png = Vec::new();
    image::codecs::png::PngEncoder::new(&mut png)
        .write_image(
            part.as_raw(),
            part.width(),
            part.height(),
            image::ExtendedColorType::Rgba8,
        )
        .map_err(|e| format!("PNG encoding failed: {e}"))?;
    Ok(Picture {
        png,
        width: part.width(),
        height: part.height(),
        px_per_point: ppp * scale,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_matches_the_standard_vectors() {
        for (i, o) in [
            ("", ""),
            ("f", "Zg=="),
            ("fo", "Zm8="),
            ("foo", "Zm9v"),
            ("foob", "Zm9vYg=="),
            ("fooba", "Zm9vYmE="),
            ("foobar", "Zm9vYmFy"),
        ] {
            assert_eq!(base64(i.as_bytes()), o);
        }
        assert_eq!(base64(&[0xfb, 0xff, 0xfe]), "+//+");
    }

    #[test]
    fn the_canvas_is_cut_out_and_scaled_down_only() {
        // a 400 x 200 frame at 2 px per point: left half red, right half blue
        let mut frame = egui::ColorImage::filled([400, 200], egui::Color32::RED);
        for y in 0..200 {
            for x in 200..400 {
                frame.pixels[y * 400 + x] = egui::Color32::BLUE;
            }
        }
        let rect = egui::Rect::from_min_max(egui::pos2(50.0, 10.0), egui::pos2(200.0, 90.0));
        let p = cut(&frame, rect, 2.0, 2000).unwrap();
        assert_eq!((p.width, p.height), (300, 160));
        assert_eq!(p.px_per_point, 2.0);
        let img = image::load_from_memory(&p.png).unwrap().to_rgba8();
        assert_eq!(img.dimensions(), (300, 160));
        assert_eq!(img.get_pixel(10, 80).0, [255, 0, 0, 255]);
        assert_eq!(img.get_pixel(290, 80).0, [0, 0, 255, 255]);
        // the cut starts at frame x = 100: the colour changes at picture x = 100
        assert_eq!(img.get_pixel(99, 5).0, [255, 0, 0, 255]);
        assert_eq!(img.get_pixel(100, 5).0, [0, 0, 255, 255]);
        let small = cut(&frame, rect, 2.0, 150).unwrap();
        assert_eq!((small.width, small.height), (150, 80));
        assert_eq!(small.px_per_point, 1.0);
        // a rectangle outside the frame is clipped; nothing visible is an error
        let off = egui::Rect::from_min_max(egui::pos2(500.0, 500.0), egui::pos2(600.0, 600.0));
        assert!(cut(&frame, off, 2.0, 2000).is_err());
    }
}
