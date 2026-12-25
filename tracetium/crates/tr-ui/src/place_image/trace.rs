//! From the bytes of a picture to solid areas with holes: read, make black and white, drop lines that are too thin,
//! follow the edges. Pure functions – no window, no board.
//!
//! The picture is worked on in cells of at most [`GRID`] per side. The edges run between the centres of a black and a
//! white cell, placed by their grey values, so a smooth (antialiased) edge stays smooth. Black cells that touch only at
//! a corner stay apart: an area never touches itself and no two areas touch.

use std::io::Cursor;
use tr_geom::boolean;
use tr_model::units::{Coord, Point};

/// The most pixels a picture may have (it is read into memory whole).
pub const MAX_PIXELS: u64 = 50_000_000;
/// The largest file that is read.
pub const MAX_FILE: u64 = 200_000_000;
/// The longer side of the picture is worked on in at most this many cells.
pub const GRID: u32 = 1024;
/// A black-and-white picture of at most this many pixels per side is drawn with the sharp corners of its pixels (a
/// matrix code, pixel art). In a larger one the steps of a slanted edge are smoothed by joining their middles.
const SMALL: u32 = 256;
/// An edge crosses the way between two cell centres in this middle part, so two edges keep a distance everywhere.
const EDGE_MIN: f32 = 0.2;
/// How far a simplified edge may be from the followed one, in cells: less than half the distance two edges keep.
const TOLERANCE: f64 = 0.13;

/// A picture in grey: 255 is white, 0 is black; what is transparent is white.
#[derive(Debug, Clone, PartialEq)]
pub struct Picture {
    /// Size of the file's picture in pixels.
    pub pixels: (u32, u32),
    /// Cells per row and rows, from the upper-left corner.
    w: usize,
    h: usize,
    grey: Vec<u8>,
    /// Pixels per cell (below 1 when the pixels of a small black-and-white picture are divided).
    step: f64,
    /// Width of the last column and height of the last row, in cells: they take what is left of the picture.
    last: (f64, f64),
}

/// Read a PNG, JPG or BMP file. `Err` = why not, for the user.
pub fn read(bytes: &[u8]) -> Result<Picture, String> {
    use image::{DynamicImage, ImageDecoder, ImageFormat, ImageReader};
    let mut reader = ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .map_err(|e| e.to_string())?;
    let Some(format @ (ImageFormat::Png | ImageFormat::Jpeg | ImageFormat::Bmp)) = reader.format()
    else {
        return Err("this is not a PNG, JPG or BMP picture".into());
    };
    let mut limits = image::Limits::default();
    limits.max_alloc = Some(MAX_PIXELS * 8);
    reader.limits(limits);
    let damaged = |e: image::ImageError| match e {
        image::ImageError::Limits(_) => "the picture is too large to read".to_string(),
        e => format!("the picture is damaged or of an unknown kind ({e})"),
    };
    let mut decoder = reader.into_decoder().map_err(damaged)?;
    let (w, h) = decoder.dimensions();
    if w == 0 || h == 0 {
        return Err("the picture is empty".into());
    }
    if u64::from(w) * u64::from(h) > MAX_PIXELS {
        return Err(format!(
            "the picture has {w} × {h} pixels, more than the {} million that are read – make it smaller first",
            MAX_PIXELS / 1_000_000
        ));
    }
    // a camera stores a turned picture with a note how to turn it
    let turn = decoder.orientation().map_err(damaged)?;
    let mut img = DynamicImage::from_decoder(decoder).map_err(damaged)?;
    // the decoder fills the rows that are missing with grey and says nothing
    if format == ImageFormat::Jpeg && !jpeg_is_whole(bytes) {
        return Err(
            "the picture is not complete, its end is missing – copy or export the file again"
                .into(),
        );
    }
    img.apply_orientation(turn);
    Ok(cells(&img.into_luma_alpha8()))
}

/// Does the JPG file reach its end marker (ITU-T T.81, B.1.1)? The marker is looked for behind the picture data only:
/// the small preview a camera stores in a header has one of its own.
fn jpeg_is_whole(bytes: &[u8]) -> bool {
    let mut at = 2; // behind the start marker
    let mut data = false;
    while let Some(&b) = bytes.get(at) {
        let next = bytes.get(at + 1).copied();
        match (b, next) {
            (0xFF, Some(0xD9)) => return data,
            // a filled 0xFF, 0xFF as data, a restart marker or a marker without a length
            (0xFF, Some(0xFF)) => at += 1,
            (0xFF, Some(0x00 | 0x01 | 0xD0..=0xD8)) => at += 2,
            (0xFF, Some(marker)) => {
                let Some(&[hi, lo]) = bytes.get(at + 2..at + 4) else {
                    return false;
                };
                data |= marker == 0xDA;
                at += 2 + usize::from(u16::from_be_bytes([hi, lo]));
            }
            _ => at += 1,
        }
    }
    false
}

/// The picture in cells.
fn cells(img: &image::GrayAlphaImage) -> Picture {
    let (pw, ph) = img.dimensions();
    let grey_at = |x: u32, y: u32| {
        let [l, a] = img.get_pixel(x, y).0;
        255 - (u32::from(255 - l) * u32::from(a) + 127) / 255
    };
    let long = pw.max(ph);
    // small and only black and white: its pixels are squares with sharp corners, so each is divided into cells
    let split = GRID / long;
    if long <= SMALL && (0..ph).all(|y| (0..pw).all(|x| matches!(grey_at(x, y), 0 | 255))) {
        let (w, h) = (pw * split, ph * split);
        let grey = (0..h)
            .flat_map(|y| (0..w).map(move |x| (x, y)))
            .map(|(x, y)| grey_at(x / split, y / split) as u8)
            .collect();
        return Picture {
            pixels: (pw, ph),
            w: w as usize,
            h: h as usize,
            grey,
            step: 1.0 / f64::from(split),
            last: (1.0, 1.0),
        };
    }
    let join = long.div_ceil(GRID);
    // the last column and row take the rest: half a cell to one and a half
    let count = |n: u32| ((n + join / 2) / join).max(1);
    let (w, h) = (count(pw), count(ph));
    let end = |i: u32, n: u32, size: u32| if i + 1 == n { size } else { (i + 1) * join };
    let mut grey = Vec::with_capacity(w as usize * h as usize);
    for y in 0..h {
        for x in 0..w {
            let (mut sum, mut n) = (0_u64, 0_u64);
            for sy in y * join..end(y, h, ph) {
                for sx in x * join..end(x, w, pw) {
                    sum += u64::from(grey_at(sx, sy));
                    n += 1;
                }
            }
            grey.push((sum / n.max(1)) as u8);
        }
    }
    Picture {
        pixels: (pw, ph),
        w: w as usize,
        h: h as usize,
        grey,
        step: f64::from(join),
        last: (
            f64::from(pw) / f64::from(join) - f64::from(w - 1),
            f64::from(ph) / f64::from(join) - f64::from(h - 1),
        ),
    }
}

/// How a picture becomes areas.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Options {
    /// Width of the whole picture; the height follows from its proportions.
    pub width: Coord,
    /// Grey values below this are black (1–255).
    pub threshold: u8,
    /// Take the white parts instead of the black ones.
    pub invert: bool,
    /// Left and right change places.
    pub mirror: bool,
    /// Lines thinner than this are left out (0 = keep all).
    pub min_line: Coord,
    /// Cut areas with a hole into pieces without one (a KiCad board has no filled shape with holes).
    pub no_holes: bool,
}

/// One area: a closed line without crossings, counter-clockwise, and the holes in it, clockwise.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Area {
    pub outer: Vec<Point>,
    pub holes: Vec<Vec<Point>>,
}

/// The areas of a picture around its middle at (0, 0), y up.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Art {
    pub areas: Vec<Area>,
    pub width: Coord,
    pub height: Coord,
}

/// More areas or corners than this are not placed: every program that opens the board would get slow.
pub const MAX_AREAS: usize = 2_000;
pub const MAX_CORNERS: usize = 100_000;

impl Art {
    pub fn too_many(&self) -> bool {
        self.areas.len() > MAX_AREAS || self.corners() > MAX_CORNERS
    }
    pub fn holes(&self) -> usize {
        self.areas.iter().map(|a| a.holes.len()).sum()
    }
    pub fn corners(&self) -> usize {
        self.rings().map(<[Point]>::len).sum()
    }
    /// Every closed line, outer ones and holes.
    pub fn rings(&self) -> impl Iterator<Item = &[Point]> {
        self.areas
            .iter()
            .flat_map(|a| std::iter::once(&a.outer).chain(&a.holes))
            .map(Vec::as_slice)
    }
}

impl Picture {
    /// Height that belongs to `width`.
    pub fn height(&self, width: Coord) -> Coord {
        (width as f64 * f64::from(self.pixels.1) / f64::from(self.pixels.0)).round() as Coord
    }
    /// Width that belongs to `height`.
    pub fn width(&self, height: Coord) -> Coord {
        (height as f64 * f64::from(self.pixels.0) / f64::from(self.pixels.1)).round() as Coord
    }

    /// The areas of the picture. Neither its width nor its height may be over 1 m (the window asks for that): the
    /// cutting of holes works with 32-bit lengths.
    pub fn trace(&self, o: &Options) -> Art {
        let cell = o.width as f64 / f64::from(self.pixels.0) * self.step;
        let limit = f32::from(o.threshold) - 0.5;
        let mut ink: Vec<bool> = self
            .grey
            .iter()
            .map(|g| (f32::from(*g) < limit) != o.invert)
            .collect();
        drop_thin(&mut ink, self.w, self.h, o.min_line as f64 / cell);
        let (width, height) = (o.width, self.height(o.width));
        // from cells to the board's length grid, around the middle of the picture
        let place = |(x, y): (f64, f64)| {
            let x = x * cell - width as f64 / 2.0;
            let y = height as f64 / 2.0 - y * cell;
            let x = if o.mirror { -x } else { x };
            Point::new(
                tr_model::units::file_len(x.round() as Coord),
                tr_model::units::file_len(y.round() as Coord),
            )
        };
        let mut areas: Vec<Area> = Vec::new();
        let mut holes: Vec<(u32, Vec<Point>)> = Vec::new();
        let mut area_of = std::collections::HashMap::new();
        for (label, ring) in self.edges(&ink, limit) {
            let outer = area2(&ring) > 0.0;
            let mut pts: Vec<Point> = simplified(&ring).into_iter().map(place).collect();
            pts.dedup();
            while pts.len() > 1 && pts.first() == pts.last() {
                pts.pop();
            }
            if pts.len() < 3 {
                continue;
            }
            // mirroring turned the direction round
            if o.mirror {
                pts.reverse();
            }
            if outer {
                area_of.insert(label, areas.len());
                areas.push(Area {
                    outer: pts,
                    holes: Vec::new(),
                });
            } else {
                holes.push((label, pts));
            }
        }
        for (label, ring) in holes {
            if let Some(a) = area_of.get(&label).and_then(|i| areas.get_mut(*i)) {
                a.holes.push(ring);
            }
        }
        let mut art = Art {
            areas,
            width,
            height,
        };
        // cutting only adds areas and corners, and takes long for thousands of holes
        if o.no_holes && !art.too_many() {
            art.areas = art.areas.into_iter().flat_map(without_holes).collect();
        }
        art
    }

    /// The closed lines around the black cells, each with the number of its connected black part; in cells, y up is
    /// positive area for an outer line.
    fn edges(&self, ink: &[bool], limit: f32) -> Vec<(u32, Vec<(f64, f64)>)> {
        let (w, h) = (self.w, self.h);
        let part = parts(ink, w, h);
        // lattice of cell centres with one white row / column around the picture
        let (lw, lh) = (w + 2, h + 2);
        let index = |x: usize, y: usize| {
            (x >= 1 && y >= 1 && x <= w && y <= h).then(|| (y - 1) * w + x - 1)
        };
        let black = |x: usize, y: usize| index(x, y).is_some_and(|i| ink[i]);
        // an edge crossing: 2 · lattice point, + 1 when it lies on the way down instead of the way right
        const NONE: u32 = u32::MAX;
        let mut next = vec![NONE; 2 * lw * lh];
        for y in 0..lh - 1 {
            for x in 0..lw - 1 {
                // the four corners of the square, clockwise on the screen, and the crossing after each
                let corner = [
                    black(x, y),
                    black(x + 1, y),
                    black(x + 1, y + 1),
                    black(x, y + 1),
                ];
                let p = y * lw + x;
                let way = [2 * p, 2 * (p + 1) + 1, 2 * (p + lw), 2 * p + 1];
                for i in 0..4 {
                    // a run of black corners starts here: its line enters before it and leaves after it
                    if corner[i] && !corner[(i + 3) % 4] {
                        let mut j = i;
                        while corner[(j + 1) % 4] {
                            j = (j + 1) % 4;
                        }
                        next[way[(i + 3) % 4]] = way[j] as u32;
                    }
                }
            }
        }
        let point = |e: usize| {
            let (x, y) = ((e / 2) % lw, (e / 2) / lw);
            let (x1, y1) = if e.is_multiple_of(2) {
                (x + 1, y)
            } else {
                (x, y + 1)
            };
            let (a, b) = (index(x, y), index(x1, y1));
            let t = match (a, b) {
                (Some(a), Some(b)) => {
                    let (va, vb) = (f32::from(self.grey[a]), f32::from(self.grey[b]));
                    // both on one side of the limit: a thin line was dropped here
                    if (va < limit) == (vb < limit) {
                        0.5
                    } else {
                        ((limit - va) / (vb - va)).clamp(EDGE_MIN, 1.0 - EDGE_MIN)
                    }
                }
                _ => 0.5, // the border of the picture
            };
            let label = [a, b]
                .into_iter()
                .flatten()
                .find(|i| ink[*i])
                .map_or(0, |i| part[i]);
            let t = f64::from(t);
            let (xa, ya) = (middle(x, w, self.last.0), middle(y, h, self.last.1));
            let (xb, yb) = (middle(x1, w, self.last.0), middle(y1, h, self.last.1));
            (label, (xa + t * (xb - xa), ya + t * (yb - ya)))
        };
        let mut out = Vec::new();
        for start in 0..next.len() {
            if next[start] == NONE {
                continue;
            }
            let label = point(start).0;
            let mut ring = Vec::new();
            let mut e = start;
            while next[e] != NONE {
                ring.push(point(e).1);
                e = std::mem::replace(&mut next[e], NONE) as usize;
            }
            out.push((label, ring));
        }
        out
    }
}

/// Where lattice point `i` of a row of `n` cells is: point 1 is the middle of the first cell, points 0 and n + 1 are as
/// far outside the picture as their neighbours are inside. The last cell is `last` cells wide.
fn middle(i: usize, n: usize, last: f64) -> f64 {
    let width = |i: usize| if i == n { last } else { 1.0 };
    match i {
        0 => -width(1) / 2.0,
        i if i <= n => (i - 1) as f64 + width(i) / 2.0,
        _ => (n - 1) as f64 + 1.5 * last,
    }
}

/// Twice the area of a ring given with y down: positive = counter-clockwise as seen.
fn area2(ring: &[(f64, f64)]) -> f64 {
    let n = ring.len();
    -(0..n)
        .map(|i| {
            let (a, b) = (ring[i], ring[(i + 1) % n]);
            a.0 * b.1 - b.0 * a.1
        })
        .sum::<f64>()
}

/// Number the parts of black cells that hang together by their sides.
fn parts(ink: &[bool], w: usize, h: usize) -> Vec<u32> {
    let mut part = vec![0_u32; ink.len()];
    let mut n = 0;
    let mut todo = Vec::new();
    for start in 0..ink.len() {
        if !ink[start] || part[start] != 0 {
            continue;
        }
        n += 1;
        part[start] = n;
        todo.push(start);
        while let Some(i) = todo.pop() {
            let (x, y) = (i % w, i / w);
            let near = [
                (x > 0).then(|| i - 1),
                (x + 1 < w).then(|| i + 1),
                (y > 0).then(|| i - w),
                (y + 1 < h).then(|| i + w),
            ];
            for j in near.into_iter().flatten() {
                if ink[j] && part[j] == 0 {
                    part[j] = n;
                    todo.push(j);
                }
            }
        }
    }
    part
}

/// Take away black cells where no disc of `line` cells across fits (corners of what stays are kept).
fn drop_thin(ink: &mut [bool], w: usize, h: usize, line: f64) {
    if line <= 1.0 {
        return;
    }
    // half cells, so that a line of an even number of cells has a middle; one white half cell around
    let (fw, fh) = (2 * w + 2, 2 * h + 2);
    let fine = |f: &dyn Fn(usize) -> bool| -> Vec<bool> {
        (0..fw * fh)
            .map(|i| {
                let (x, y) = (i % fw, i / fw);
                (1..=2 * w).contains(&x)
                    && (1..=2 * h).contains(&y)
                    && f((y - 1) / 2 * w + (x - 1) / 2)
            })
            .collect()
    };
    let black = fine(&|i| ink[i]);
    // a half cell counts by its middle; 0.01 for a line that is exactly as wide as asked
    let far = (line - 0.01).powi(2);
    let core: Vec<bool> = distance2(&black, fw, fh)
        .into_iter()
        .map(|d| d as f64 >= far)
        .collect();
    let outside: Vec<bool> = core.iter().map(|c| !c).collect();
    let to_core = distance2(&outside, fw, fh);
    // √2 · the radius reaches the corner of a square around the disc
    let near = 2.0 * line * line + 1.0;
    let any_core = core.contains(&true);
    for (i, cell) in ink.iter_mut().enumerate() {
        let (x, y) = (2 * (i % w) + 1, 2 * (i / w) + 1);
        *cell &= any_core
            && [(x, y), (x + 1, y), (x, y + 1), (x + 1, y + 1)]
                .into_iter()
                .any(|(x, y)| to_core[y * fw + x] as f64 <= near);
    }
}

/// For every `true` cell the squared distance to the nearest `false` one, 0 for the `false` ones (Meijster, Roerdink,
/// Hesselink: "A general algorithm for computing distance transforms in linear time"). Without any `false` cell the
/// distances are larger than the picture.
fn distance2(set: &[bool], w: usize, h: usize) -> Vec<i64> {
    let inf = (w + h) as i64;
    let mut g = vec![0_i64; w * h];
    for x in 0..w {
        let mut d = inf;
        for y in 0..h {
            d = if set[y * w + x] { (d + 1).min(inf) } else { 0 };
            g[y * w + x] = d;
        }
        let mut d = inf;
        for y in (0..h).rev() {
            d = if set[y * w + x] { (d + 1).min(inf) } else { 0 };
            g[y * w + x] = g[y * w + x].min(d);
        }
    }
    let mut out = vec![0_i64; w * h];
    let (mut s, mut t) = (vec![0_usize; w], vec![0_i64; w]);
    for y in 0..h {
        let g = &g[y * w..(y + 1) * w];
        let f = |x: i64, i: usize| (x - i as i64).pow(2) + g[i].pow(2);
        let mut q = 0_usize;
        (s[0], t[0]) = (0, 0);
        let mut empty = false;
        for u in 1..w {
            while !empty && f(t[q], s[q]) > f(t[q], u) {
                if q == 0 {
                    empty = true;
                } else {
                    q -= 1;
                }
            }
            if empty {
                (s[0], t[0], q, empty) = (u, 0, 0, false);
            } else {
                let (i, v) = (s[q] as i64, u as i64);
                let at = 1 + (v * v - i * i + g[u].pow(2) - g[s[q]].pow(2)).div_euclid(2 * (v - i));
                if at < w as i64 {
                    q += 1;
                    (s[q], t[q]) = (u, at);
                }
            }
        }
        for u in (0..w).rev() {
            out[y * w + u] = f(u as i64, s[q]);
            if u as i64 == t[q] {
                q = q.saturating_sub(1);
            }
        }
    }
    out
}

/// The ring with the corners left out that lie within [`TOLERANCE`] of the line between their neighbours
/// (Douglas – Peucker). A result that would cross itself is not used.
fn simplified(ring: &[(f64, f64)]) -> Vec<(f64, f64)> {
    let n = ring.len();
    if n < 5 {
        return ring.to_vec();
    }
    let d2 = |a: (f64, f64), b: (f64, f64)| (a.0 - b.0).powi(2) + (a.1 - b.1).powi(2);
    // start in a corner of the shape: the point farthest from the first one
    let first = (0..n)
        .max_by(|a, b| d2(ring[*a], ring[0]).total_cmp(&d2(ring[*b], ring[0])))
        .unwrap_or(0);
    let at = |i: usize| ring[(first + i) % n];
    let half = (0..n)
        .max_by(|a, b| d2(at(*a), at(0)).total_cmp(&d2(at(*b), at(0))))
        .unwrap_or(n / 2);
    let mut keep = vec![false; n + 1];
    (keep[0], keep[half], keep[n]) = (true, true, true);
    let mut todo = vec![(0, half), (half, n)];
    while let Some((i, j)) = todo.pop() {
        let (a, b) = (at(i), at(j));
        let (dx, dy) = (b.0 - a.0, b.1 - a.1);
        let len2 = dx * dx + dy * dy;
        let off = |p: (f64, f64)| {
            let t = if len2 > 0.0 {
                (((p.0 - a.0) * dx + (p.1 - a.1) * dy) / len2).clamp(0.0, 1.0)
            } else {
                0.0
            };
            d2(p, (a.0 + t * dx, a.1 + t * dy))
        };
        let worst = (i + 1..j)
            .map(|k| (k, off(at(k))))
            .max_by(|a, b| a.1.total_cmp(&b.1));
        if let Some((k, _)) = worst.filter(|(_, d)| *d > TOLERANCE * TOLERANCE) {
            keep[k] = true;
            todo.extend([(i, k), (k, j)]);
        }
    }
    let out: Vec<(f64, f64)> = (0..n).filter(|i| keep[*i]).map(at).collect();
    if out.len() < 3 || crosses_itself(&out) {
        return ring.to_vec();
    }
    out
}

/// Do two sides of the ring that are not neighbours touch?
pub(crate) fn crosses_itself(ring: &[(f64, f64)]) -> bool {
    let n = ring.len();
    let side = |i: usize| (ring[i], ring[(i + 1) % n]);
    let mut order: Vec<usize> = (0..n).collect();
    let low = |i: usize| side(i).0 .1.min(side(i).1 .1);
    let high = |i: usize| side(i).0 .1.max(side(i).1 .1);
    order.sort_by(|a, b| low(*a).total_cmp(&low(*b)));
    let turn = |a: (f64, f64), b: (f64, f64), c: (f64, f64)| {
        (b.0 - a.0) * (c.1 - a.1) - (b.1 - a.1) * (c.0 - a.0)
    };
    for (k, &i) in order.iter().enumerate() {
        let (a, b) = side(i);
        for &j in order[k + 1..].iter().take_while(|j| low(**j) <= high(i)) {
            if (i + 1) % n == j || (j + 1) % n == i {
                continue;
            }
            let (c, d) = side(j);
            let apart = a.0.max(b.0) < c.0.min(d.0) || c.0.max(d.0) < a.0.min(b.0);
            if !apart
                && turn(a, b, c) * turn(a, b, d) <= 0.0
                && turn(c, d, a) * turn(c, d, b) <= 0.0
            {
                return true;
            }
        }
    }
    false
}

/// Pieces of `a` without holes that together cover the same area: it is cut through the middle of a hole until none is
/// left. Neighbouring pieces overlap a little, so no gap shows between them.
fn without_holes(a: Area) -> Vec<Area> {
    let shape = std::iter::once(&a.outer)
        .chain(&a.holes)
        .map(|r| r.iter().map(|p| boolean::ip(*p)).collect::<Vec<_>>())
        .collect::<Vec<_>>();
    let mut todo = vec![shape];
    let mut out = Vec::new();
    while let Some(shape) = todo.pop() {
        // the boxes of the holes along x and along y
        let sides = |f: fn(&boolean::IP) -> i32| {
            let mut v: Vec<(i32, i32)> = shape[1..]
                .iter()
                .map(|h| {
                    let at = h.iter().map(f);
                    (at.clone().min().unwrap_or(0), at.max().unwrap_or(0))
                })
                .collect();
            v.sort_unstable();
            v
        };
        let (x, y) = (sides(|p| p.x), sides(|p| p.y));
        let spread = |v: &[(i32, i32)]| match (v.first(), v.last()) {
            (Some(a), Some(b)) => b.0 - a.0,
            _ => 0,
        };
        let across = spread(&x) >= spread(&y);
        // the hole in the middle of the row: each half then has about half of the holes
        let row = if across { &x } else { &y };
        let Some(&(lo, hi)) = row.get(row.len() / 2) else {
            out.extend(shape.into_iter().next().map(|r| Area {
                outer: r.into_iter().map(|p| place_piece(boolean::pt(p))).collect(),
                holes: Vec::new(),
            }));
            continue;
        };
        let middle = lo + (hi - lo) / 2;
        // the overlap, well inside the hole
        let over = ((hi - lo) / 8).min(10_000);
        const FAR: i32 = (1 << 30) - 1;
        let half = |from: i32, to: i32| {
            let corners = [(from, -FAR), (to, -FAR), (to, FAR), (from, FAR)];
            let ring = corners.map(|(u, v)| {
                let (x, y) = if across { (u, v) } else { (v, u) };
                boolean::IP::new(x, y)
            });
            vec![vec![ring.to_vec()]]
        };
        let whole = vec![shape];
        todo.extend(boolean::difference(&whole, &half(middle + over, FAR)));
        todo.extend(boolean::difference(&whole, &half(-FAR, middle - over)));
    }
    out
}

fn place_piece(p: Point) -> Point {
    Point::new(
        tr_model::units::file_len(p.x),
        tr_model::units::file_len(p.y),
    )
}

#[cfg(test)]
#[path = "trace_tests.rs"]
mod tests;
