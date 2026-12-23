//! Pictures of the solved fields: one raster per net and layer, as a PNG inside the page.
//!
//! The raster uses only basic arithmetic and square roots, so the same result gives the same bytes everywhere.

use tr_pdn::{LayerField, Point};

/// Largest size of the drawn copper in pixels.
const MAX_WIDTH: f64 = 960.0;
const MAX_HEIGHT: f64 = 540.0;
/// Empty border around the copper in pixels (room for the markers).
const BORDER: f64 = 14.0;
/// Steps of the colour scale in the picture.
const STEPS: usize = 200;
/// Palette index of the background, of the dark and of the light hatch line; the scale starts after them.
const BACKGROUND: u8 = 0;
const HATCH_DARK: u8 = 1;
const HATCH_LIGHT: u8 = 2;
const SCALE_START: usize = 3;

/// Support colours of the scale, dark (low) to light (high), the same as on the board: `PDN_SCALE` of `tr-render`
/// (an engine crate must not depend on it; a test compares the two).
const SCALE: [[u8; 3]; 5] = [
    [0x3d, 0x2c, 0x8d],
    [0x8a, 0x3a, 0x9c],
    [0xd2, 0x55, 0x7a],
    [0xf5, 0x93, 0x5a],
    [0xfd, 0xe5, 0x8a],
];
/// Dark and light ink of the hatch: `PDN_INK_DARK` and `PDN_INK_LIGHT` of `tr-render`.
const INK_DARK: [u8; 3] = [0x11, 0x12, 0x14];
const INK_LIGHT: [u8; 3] = [0xf4, 0xf5, 0xf7];

/// Colour of the scale at `t` (0 = low, 1 = high).
pub(crate) fn scale_colour(t: f64) -> [u8; 3] {
    let t = if t.is_finite() {
        t.clamp(0.0, 1.0)
    } else {
        0.0
    };
    let x = t * (SCALE.len() - 1) as f64;
    let i = (x as usize).min(SCALE.len() - 2);
    let f = x - i as f64;
    std::array::from_fn(|c| {
        let (a, b) = (f64::from(SCALE[i][c]), f64::from(SCALE[i + 1][c]));
        (a + (b - a) * f).round() as u8
    })
}

/// Length of a current density vector.
pub(crate) fn magnitude(j: [f64; 2]) -> f64 {
    (j[0] * j[0] + j[1] * j[1]).sqrt()
}

/// What the drop of a rail is counted from, in the absolute voltages of the result.
#[derive(Clone, Copy)]
pub(crate) enum Zero {
    /// Voltage the source delivers to a supply net; `sign` is that of the rail's nominal voltage.
    Supply { volts: f64, sign: f64 },
    /// Voltage of the source's return pin on a return net.
    Return { volts: f64 },
}

impl Zero {
    /// The voltage without a drop.
    pub(crate) fn volts(self) -> f64 {
        match self {
            Self::Supply { volts, .. } | Self::Return { volts } => volts,
        }
    }

    /// Drop at a place with this voltage, as [`tr_pdn::RailResult::worst_drop`] defines it.
    pub(crate) fn drop_at(self, voltage: f64) -> f64 {
        let d = match self {
            Self::Supply { volts, sign } => (volts - voltage) * sign,
            Self::Return { volts } => (voltage - volts).abs(),
        };
        // the solver's rounding at the source itself
        if d.abs() < 1e-9 {
            0.0
        } else {
            d
        }
    }
}

/// Value that the `share` of the copper area does not exceed. Weighted by area as on the board, not by the number of
/// triangles: the mesh is finest at the corners that peak. `None` without usable triangles.
pub(crate) fn density_at_share(fields: &[&LayerField], share: f64) -> Option<f64> {
    let mut parts: Vec<(f64, f64)> = Vec::new();
    for f in fields {
        for (t, tri) in f.triangles.iter().enumerate() {
            let node = |k: usize| f.nodes.get(usize::try_from(tri[k]).ok()?).copied();
            let (Some(a), Some(b), Some(c), Some(v)) =
                (node(0), node(1), node(2), Value::Density.corners(f, t))
            else {
                continue;
            };
            let area = cross((a.x, a.y), (b.x, b.y), (c.x, c.y)).abs() / 2.0;
            if area.is_finite() {
                parts.push((v[0], area));
            }
        }
    }
    parts.sort_by(|a, b| a.0.total_cmp(&b.0));
    let target = parts.iter().map(|p| p.1).sum::<f64>() * share;
    let mut sum = 0.0;
    let reached = parts.iter().find(|p| {
        sum += p.1;
        sum >= target
    });
    reached.or(parts.last()).map(|p| p.0)
}

/// How the pixels of a triangle get their value.
#[derive(Clone, Copy)]
pub(crate) enum Value {
    /// Node voltage, linear inside a triangle.
    Voltage,
    /// Drop of the node voltage, linear inside a triangle.
    Drop(Zero),
    /// Magnitude of the current density, constant in a triangle.
    Density,
}

impl Value {
    /// Values at the corners of triangle `t`; `None` when the field's lists do not hold it or a value is not finite.
    pub(crate) fn corners(self, f: &LayerField, t: usize) -> Option<[f64; 3]> {
        let tri = f.triangles.get(t)?;
        let volt = |k: usize| f.voltage.get(usize::try_from(tri[k]).ok()?).copied();
        let v = match self {
            Self::Voltage => [volt(0)?, volt(1)?, volt(2)?],
            Self::Drop(zero) => [
                zero.drop_at(volt(0)?),
                zero.drop_at(volt(1)?),
                zero.drop_at(volt(2)?),
            ],
            Self::Density => [magnitude(*f.current_density.get(t)?); 3],
        };
        v.iter().all(|x| x.is_finite()).then_some(v)
    }
}

/// The part of the board a set of pictures shows, and its size in pixels.
#[derive(Clone, Copy)]
pub(crate) struct Frame {
    min: Point,
    max: Point,
    /// Pixels per metre.
    scale: f64,
    pub(crate) width: usize,
    pub(crate) height: usize,
}

impl Frame {
    /// Frame around all nodes of `fields`; `None` when they span no area that can be drawn.
    pub(crate) fn around(fields: &[&LayerField]) -> Option<Self> {
        let mut min = Point::new(f64::INFINITY, f64::INFINITY);
        let mut max = Point::new(f64::NEG_INFINITY, f64::NEG_INFINITY);
        for p in fields.iter().flat_map(|f| &f.nodes) {
            if p.x.is_finite() && p.y.is_finite() {
                min = Point::new(min.x.min(p.x), min.y.min(p.y));
                max = Point::new(max.x.max(p.x), max.y.max(p.y));
            }
        }
        let (dx, dy) = (max.x - min.x, max.y - min.y);
        let scale = (MAX_WIDTH / dx).min(MAX_HEIGHT / dy);
        if !(dx > 0.0 && dy > 0.0 && scale.is_finite() && scale > 0.0) {
            return None;
        }
        // at most MAX_WIDTH + 2 · BORDER, so the casts are exact
        let pixels = |d: f64| (d * scale + 2.0 * BORDER).ceil() as usize;
        Some(Self {
            min,
            max,
            scale,
            width: pixels(dx),
            height: pixels(dy),
        })
    }

    /// Board point → picture coordinates (Y down).
    pub(crate) fn place(&self, p: Point) -> (f64, f64) {
        (
            (p.x - self.min.x) * self.scale + BORDER,
            (self.max.y - p.y) * self.scale + BORDER,
        )
    }

    /// The point lies in the drawn area.
    pub(crate) fn contains(&self, p: Point) -> bool {
        (self.min.x..=self.max.x).contains(&p.x) && (self.min.y..=self.max.y).contains(&p.y)
    }
}

/// One value per pixel; NaN = no copper. A pixel touched by several triangles keeps the largest value, so a small
/// hot spot is never painted over and the order of the triangles does not matter.
struct Raster {
    width: usize,
    height: usize,
    values: Vec<f64>,
}

impl Raster {
    fn put(&mut self, x: f64, y: f64, v: f64) {
        if x < 0.0 || y < 0.0 {
            return;
        }
        let (x, y) = (x as usize, y as usize);
        if x < self.width && y < self.height {
            let slot = &mut self.values[y * self.width + x];
            // f64::max ignores the NaN of an empty pixel
            *slot = slot.max(v);
        }
    }

    /// Fills the pixels whose centre lies in the triangle, and those under its edges: copper narrower than a pixel
    /// stays visible.
    fn triangle(&mut self, p: [(f64, f64); 3], v: [f64; 3]) {
        for (a, b) in [(0, 1), (1, 2), (2, 0)] {
            let (dx, dy) = (p[b].0 - p[a].0, p[b].1 - p[a].1);
            let n = dx.abs().max(dy.abs()).ceil().max(1.0);
            let mut i = 0.0;
            while i <= n {
                let t = i / n;
                self.put(p[a].0 + dx * t, p[a].1 + dy * t, v[a] + (v[b] - v[a]) * t);
                i += 1.0;
            }
        }
        let area = cross(p[0], p[1], p[2]);
        if area == 0.0 {
            return;
        }
        let range = |a: f64, b: f64, c: f64, n: usize| {
            let lo = a.min(b).min(c).floor().max(0.0) as usize;
            let hi = a.max(b).max(c).ceil().max(0.0) as usize;
            lo..hi.min(n)
        };
        for y in range(p[0].1, p[1].1, p[2].1, self.height) {
            for x in range(p[0].0, p[1].0, p[2].0, self.width) {
                let c = (x as f64 + 0.5, y as f64 + 0.5);
                let w0 = cross(p[1], p[2], c) / area;
                let w1 = cross(p[2], p[0], c) / area;
                let w2 = 1.0 - w0 - w1;
                if w0 >= 0.0 && w1 >= 0.0 && w2 >= 0.0 {
                    self.put(c.0, c.1, w0 * v[0] + w1 * v[1] + w2 * v[2]);
                }
            }
        }
    }
}

fn cross(a: (f64, f64), b: (f64, f64), c: (f64, f64)) -> f64 {
    (b.0 - a.0) * (c.1 - a.1) - (b.1 - a.1) * (c.0 - a.0)
}

/// Draws `fields` as a PNG file. Colours run from `range.0` to `range.1`; values above `limit` are hatched.
pub(crate) fn png(
    frame: &Frame,
    fields: &[&LayerField],
    value: Value,
    range: (f64, f64),
    limit: Option<f64>,
) -> Vec<u8> {
    let (w, h) = (frame.width, frame.height);
    let mut raster = Raster {
        width: w,
        height: h,
        values: vec![f64::NAN; w * h],
    };
    for f in fields {
        for (t, tri) in f.triangles.iter().enumerate() {
            let node = |k: usize| {
                let p = f.nodes.get(usize::try_from(tri[k]).ok()?)?;
                (p.x.is_finite() && p.y.is_finite()).then(|| frame.place(*p))
            };
            if let (Some(a), Some(b), Some(c), Some(v)) =
                (node(0), node(1), node(2), value.corners(f, t))
            {
                raster.triangle([a, b, c], v);
            }
        }
    }
    let span = range.1 - range.0;
    // rows of palette indices, each after its filter byte (0 = none)
    let mut rows = Vec::with_capacity((w + 1) * h);
    for y in 0..h {
        rows.push(0);
        for x in 0..w {
            let v = raster.values[y * w + x];
            rows.push(if v.is_nan() {
                BACKGROUND
            } else {
                match (limit.is_some_and(|l| v > l), (x + y) % 8) {
                    (true, 0 | 1) => HATCH_DARK,
                    (true, 2) => HATCH_LIGHT,
                    _ => {
                        let t = if span > 0.0 {
                            ((v - range.0) / span).clamp(0.0, 1.0)
                        } else {
                            0.0
                        };
                        (SCALE_START + (t * (STEPS - 1) as f64).round() as usize) as u8
                    }
                }
            });
        }
    }
    let mut palette = vec![[238, 238, 238], INK_DARK, INK_LIGHT];
    palette.extend((0..STEPS).map(|i| scale_colour(i as f64 / (STEPS - 1) as f64)));
    encode(w, h, &palette.concat(), &rows)
}

/// A PNG file with one palette byte per pixel.
fn encode(width: usize, height: usize, palette: &[u8], rows: &[u8]) -> Vec<u8> {
    let size = |n: usize| {
        u32::try_from(n)
            .expect("a frame is at most MAX_WIDTH + 2 BORDER pixels wide")
            .to_be_bytes()
    };
    let mut head = Vec::from(size(width));
    head.extend(size(height));
    // 8 bits, palette colour, standard compression and filter, not interlaced
    head.extend([8, 3, 0, 0, 0]);
    let mut out = Vec::from(*b"\x89PNG\r\n\x1a\n");
    chunk(&mut out, *b"IHDR", &head);
    chunk(&mut out, *b"PLTE", palette);
    chunk(
        &mut out,
        *b"IDAT",
        &miniz_oxide::deflate::compress_to_vec_zlib(rows, 6),
    );
    chunk(&mut out, *b"IEND", &[]);
    out
}

fn chunk(out: &mut Vec<u8>, kind: [u8; 4], data: &[u8]) {
    let len = u32::try_from(data.len()).expect("a picture of at most 1000 x 1000 pixels");
    out.extend(len.to_be_bytes());
    let start = out.len();
    out.extend(kind);
    out.extend(data);
    let crc = crc32(&out[start..]);
    out.extend(crc.to_be_bytes());
}

/// CRC-32 of PNG (ISO 3309, polynomial 0xEDB88320).
fn crc32(data: &[u8]) -> u32 {
    !data.iter().fold(!0u32, |crc, b| {
        (0..8).fold(crc ^ u32::from(*b), |c, _| {
            (c >> 1) ^ (0xEDB8_8320 & (c & 1).wrapping_neg())
        })
    })
}

/// Base64 (RFC 4648, with padding) for a `data:` link.
pub(crate) fn base64(data: &[u8]) -> String {
    const DIGITS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for c in data.chunks(3) {
        let byte = |i: usize| u32::from(c.get(i).copied().unwrap_or(0));
        let n = byte(0) << 16 | byte(1) << 8 | byte(2);
        for i in 0..4 {
            out.push(if i <= c.len() {
                char::from(DIGITS[(n >> (18 - 6 * i) & 63) as usize])
            } else {
                '='
            });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use tr_pdn::{LayerIndex, NetKey};

    /// Two triangles of a 2 x 1 rectangle, the right one with ten times the density of the left one.
    fn field() -> LayerField {
        LayerField {
            net: NetKey("n".into()),
            layer: LayerIndex(0),
            nodes: vec![
                Point::new(0.0, 0.0),
                Point::new(2.0, 0.0),
                Point::new(2.0, 1.0),
                Point::new(0.0, 1.0),
            ],
            triangles: vec![[0, 1, 2], [0, 2, 3]],
            voltage: vec![0.0, 2.0, 2.0, 0.0],
            current_density: vec![[3.0, 4.0], [50.0, 0.0]],
        }
    }

    /// (width, palette indices without filter bytes) of a picture made by [`png`].
    fn pixels(file: &[u8]) -> (usize, Vec<u8>) {
        let width = u32::from_be_bytes(file[16..20].try_into().unwrap()) as usize;
        let at = file.windows(4).position(|w| w == b"IDAT").unwrap();
        let len = u32::from_be_bytes(file[at - 4..at].try_into().unwrap()) as usize;
        let rows =
            miniz_oxide::inflate::decompress_to_vec_zlib(&file[at + 4..at + 4 + len]).unwrap();
        let px = rows
            .chunks(width + 1)
            .flat_map(|r| r[1..].to_vec())
            .collect();
        (width, px)
    }

    #[test]
    fn checksum_and_base64_match_their_published_test_values() {
        assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
        for (plain, coded) in [
            ("", ""),
            ("f", "Zg=="),
            ("fo", "Zm8="),
            ("foo", "Zm9v"),
            ("foobar", "Zm9vYmFy"),
        ] {
            assert_eq!(base64(plain.as_bytes()), coded);
        }
    }

    #[test]
    fn the_scale_gets_lighter_from_step_to_step() {
        let grey = |i: usize| {
            let [r, g, b] = scale_colour(i as f64 / 50.0).map(f64::from);
            0.2126 * r + 0.7152 * g + 0.0722 * b
        };
        assert!((1..=50).all(|i| grey(i) > grey(i - 1)));
    }

    /// Colours of a constant in the source of the board's palette.
    fn board_colours(name: &str) -> Vec<[u8; 3]> {
        let source = include_str!("../../tr-render/src/palette.rs");
        let start = source.find(&format!("pub const {name}:")).unwrap();
        let from = start + source[start..].find('=').unwrap();
        let item = &source[from..from + source[from..].find(';').unwrap()];
        item.split("hex(0x")
            .skip(1)
            .map(|h| {
                let v = u32::from_str_radix(&h[..6], 16).unwrap();
                [(v >> 16) as u8, (v >> 8) as u8, v as u8]
            })
            .collect()
    }

    #[test]
    fn the_report_has_the_colours_of_the_map_on_the_board() {
        assert_eq!(board_colours("PDN_SCALE"), SCALE);
        assert_eq!(board_colours("PDN_INK_DARK"), [INK_DARK]);
        assert_eq!(board_colours("PDN_INK_LIGHT"), [INK_LIGHT]);
    }

    #[test]
    fn the_density_scale_counts_area_and_not_triangles() {
        let mut f = field();
        // many tiny triangles with a high density in a corner
        for _ in 0..100 {
            f.triangles.push([4, 5, 6]);
            f.current_density.push([900.0, 0.0]);
        }
        f.nodes.extend([
            Point::new(0.0, 0.0),
            Point::new(0.001, 0.0),
            Point::new(0.0, 0.001),
        ]);
        assert_eq!(density_at_share(&[&f], 0.995), Some(50.0));
        assert_eq!(density_at_share(&[&f], 1.0), Some(900.0));
        assert_eq!(density_at_share(&[], 0.995), None);
    }

    #[test]
    fn only_copper_above_the_limit_is_hatched() {
        let f = field();
        let frame = Frame::around(&[&f]).unwrap();
        let hatched = |limit| {
            let (w, px) = pixels(&png(&frame, &[&f], Value::Density, (0.0, 50.0), limit));
            let at = |x: f64, y: f64| {
                let (px_x, px_y) = frame.place(Point::new(x, y));
                // a run of 8 pixels crosses every hatch line
                let start = px_y as usize * w + px_x as usize;
                px[start..start + 8].contains(&HATCH_DARK)
            };
            (at(1.5, 0.3), at(0.5, 0.7))
        };
        assert_eq!(hatched(None), (false, false));
        assert_eq!(hatched(Some(10.0)), (false, true));
        assert_eq!(hatched(Some(50.0)), (false, false), "equal is not above");
    }

    #[test]
    fn voltage_is_smooth_and_density_is_flat_in_a_triangle() {
        let f = field();
        let frame = Frame::around(&[&f]).unwrap();
        let row = |value, range| {
            let (w, px) = pixels(&png(&frame, &[&f], value, range, None));
            let (x, y) = frame.place(Point::new(1.2, 0.3));
            let start = y as usize * w + x as usize;
            px[start..start + 300].to_vec()
        };
        let volts = row(Value::Voltage, (0.0, 2.0));
        assert!(volts.windows(2).all(|w| w[0] <= w[1]) && volts[0] < volts[299]);
        let density = row(Value::Density, (0.0, 50.0));
        assert!(density.iter().all(|p| *p == density[0]));
    }

    #[test]
    fn copper_narrower_than_a_pixel_stays_visible() {
        let mut f = field();
        // a 0.1 mm track of 1 m
        f.nodes = vec![
            Point::new(0.0, 0.0),
            Point::new(1.0, 0.0),
            Point::new(1.0, 1e-4),
            Point::new(0.0, 1e-4),
        ];
        let frame = Frame::around(&[&f]).unwrap();
        let (w, px) = pixels(&png(&frame, &[&f], Value::Voltage, (0.0, 2.0), None));
        let painted = (0..w)
            .filter(|x| px.chunks(w).any(|r| r[*x] != BACKGROUND))
            .count();
        assert!(painted >= 960, "{painted} columns painted");
    }

    #[test]
    fn broken_fields_are_left_out_without_a_panic() {
        let mut f = field();
        f.triangles.push([0, 1, 99]);
        f.triangles.push([0, 1, 2]);
        f.nodes[3].x = f64::NAN;
        let frame = Frame::around(&[&f]).unwrap();
        png(&frame, &[&f], Value::Density, (0.0, f64::NAN), Some(1.0));
        f.nodes.truncate(1);
        assert!(Frame::around(&[&f]).is_none());
        assert!(Frame::around(&[]).is_none());
    }
}
