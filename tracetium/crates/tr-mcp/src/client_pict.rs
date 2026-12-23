//! Picture helpers of the test client ([`crate::client`]): the PNG of a `get_image` result and what is drawn in it.
//! Moved out of client.rs (G22 / G23: client.rs stays under its size ceiling).
use crate::client::want;
use serde_json::Value;

/// The PNG of a `get_image` result, decoded, with its structured content.
pub(crate) fn picture(r: &Value) -> Result<(image::RgbaImage, Value), String> {
    want(r["isError"] == false, || {
        format!("get_image: {}", r["content"])
    })?;
    let c = &r["content"][0];
    want(c["type"] == "image" && c["mimeType"] == "image/png", || {
        "the first content item is not a PNG image".to_string()
    })?;
    let png = unbase64(c["data"].as_str().unwrap_or_default())?;
    let img = image::load_from_memory_with_format(&png, image::ImageFormat::Png)
        .map_err(|e| format!("the picture is not a PNG: {e}"))?
        .to_rgba8();
    let d = r["structuredContent"].clone();
    want(
        u64::from(img.width()) == d["width_px"].as_u64().unwrap_or(0)
            && u64::from(img.height()) == d["height_px"].as_u64().unwrap_or(0),
        || {
            format!(
                "picture {} x {} but the result says {d}",
                img.width(),
                img.height()
            )
        },
    )?;
    Ok((img, d))
}

fn unbase64(s: &str) -> Result<Vec<u8>, String> {
    let val = |c: u8| -> Result<u32, String> {
        Ok(match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => return Err(format!("not base64: byte {c}")),
        } as u32)
    };
    let b = s.as_bytes();
    want(b.len().is_multiple_of(4), || {
        "base64 length is not a multiple of 4".to_string()
    })?;
    let mut out = Vec::with_capacity(b.len() / 4 * 3);
    for q in b.chunks(4) {
        let pad = q.iter().rev().take_while(|c| **c == b'=').count();
        let mut n = 0u32;
        for c in &q[..4 - pad] {
            n = (n << 6) | val(*c)?;
        }
        n <<= 6 * pad as u32;
        out.push((n >> 16) as u8);
        if pad < 2 {
            out.push((n >> 8) as u8);
        }
        if pad < 1 {
            out.push(n as u8);
        }
    }
    Ok(out)
}

/// Pixels that differ from the picture's background (its bottom-left corner) inside the box of `half` units around
/// the document point (`x`, `y`), using the picture's own scale data.
pub(crate) fn drawn_near(img: &image::RgbaImage, d: &Value, x: f64, y: f64, half: f64) -> usize {
    let (x1, y1) = (
        d["shown"]["x1"].as_f64().unwrap_or(0.0),
        d["shown"]["y1"].as_f64().unwrap_or(0.0),
    );
    let k = d["px_per_unit"].as_f64().unwrap_or(0.0);
    let (w, h) = (img.width() as i64, img.height() as i64);
    let bg = img.get_pixel(1, (h - 2).max(0) as u32).0;
    let (cx, cy) = (((x - x1) * k) as i64, h - ((y - y1) * k) as i64);
    let r = (half * k) as i64;
    let mut n = 0;
    for py in (cy - r).max(0)..(cy + r).min(h) {
        for px in (cx - r).max(0)..(cx + r).min(w) {
            let p = img.get_pixel(px as u32, py as u32).0;
            if (0..3).any(|i| (i32::from(p[i]) - i32::from(bg[i])).abs() > 40) {
                n += 1;
            }
        }
    }
    n
}

/// Pixels of the whole picture whose colour `is` true.
pub(crate) fn tinted(img: &image::RgbaImage, is: impl Fn([u8; 4]) -> bool) -> usize {
    img.pixels().filter(|p| is(p.0)).count()
}

/// The picture's pixel at the document point (`x`, `y`), by the picture's own scale data.
pub(crate) fn pixel_at(img: &image::RgbaImage, d: &Value, x: f64, y: f64) -> [u8; 4] {
    let (x1, y1) = (
        d["shown"]["x1"].as_f64().unwrap_or(0.0),
        d["shown"]["y1"].as_f64().unwrap_or(0.0),
    );
    let k = d["px_per_unit"].as_f64().unwrap_or(0.0);
    let (w, h) = (img.width() as i64, img.height() as i64);
    let (px, py) = (((x - x1) * k) as i64, h - ((y - y1) * k) as i64);
    img.get_pixel(px.clamp(0, w - 1) as u32, py.clamp(0, h - 1) as u32)
        .0
}

/// Area in mm² of a square of `side` mm grown by `d` mm on every side with round corners (the Minkowski sum of the
/// square and a disc of radius `d`): the copper a pour loses to a square hole it keeps `d` away from.
pub(crate) fn grown_square_mm2(side: f64, d: f64) -> f64 {
    side * side + 4.0 * side * d + std::f64::consts::PI * d * d
}
