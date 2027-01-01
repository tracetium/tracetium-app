//! Vector PDF of board layers and assembly drawings – a minimal own PDF 1.7 writer (no dependencies).
//!
//! Decision (DESIGN §6): board text uses only the base-14 font Helvetica (WinAnsi, never embedded); geometry is exact
//! vector paths (arcs as cubic Béziers, ≤ 90° per segment, radial error < 0.03 %). Schematic sheet text can use
//! embedded TrueType fonts ([`PdfFont`], [`write_pdf_fonts`] – the document's own font, QUEUE Q-055), written as
//! Type0 / Identity-H fonts (2-byte glyph ids + a ToUnicode map) so every character the face has reaches the page and
//! text extraction (Czech č ř ě ů …, QUEUE Q-379).
//!
//! User space: millimetres (`cm` scales by 72/25.4), board Y up = PDF Y up. Content streams are uncompressed so the
//! output is deterministic and diffable.

use std::fmt::Write as _;

use tr_model::{Board, Layer, Side};

use crate::geom::{Nm, Pt};
use crate::gerber::{ApShape, LayerImage, Prim};
use crate::image::{layer_image, OutLayer};
use crate::pdf_outline::Bookmark;

pub(crate) const PT_PER_MM: f64 = 72.0 / 25.4;
/// Margin around the board (mm) and title height (mm).
const MARGIN: f64 = 10.0;
const TITLE: f64 = 4.0;
/// Bézier circle constant.
const KAPPA: f64 = 0.552_284_749_830_793_4;

/// One finished page: size in mm and content stream.
pub struct Page {
    pub w_mm: f64,
    pub h_mm: f64,
    pub content: String,
}

/// Number with ≤ 4 decimals, trailing zeros trimmed, followed by a space. Integer formatting (hot path).
pub(crate) fn n(out: &mut String, v: f64) {
    let q = (v * 10_000.0).round() as i64;
    if q < 0 {
        out.push('-');
    }
    let u = q.unsigned_abs();
    let (int, mut frac) = (u / 10_000, u % 10_000);
    let mut buf = [0u8; 20];
    let mut i = buf.len();
    let mut x = int;
    loop {
        i -= 1;
        buf[i] = b'0' + (x % 10) as u8;
        x /= 10;
        if x == 0 {
            break;
        }
    }
    out.push_str(std::str::from_utf8(&buf[i..]).expect("ascii"));
    if frac != 0 {
        let mut digits = 4;
        while frac % 10 == 0 {
            frac /= 10;
            digits -= 1;
        }
        out.push('.');
        let mut d = [b'0'; 4];
        for k in (0..digits).rev() {
            d[k] = b'0' + (frac % 10) as u8;
            frac /= 10;
        }
        out.push_str(std::str::from_utf8(&d[..digits]).expect("ascii"));
    }
    out.push(' ');
}

fn mm(v: Nm) -> f64 {
    v as f64 / 1e6
}

fn p(out: &mut String, x: f64, y: f64) {
    n(out, x);
    n(out, y);
}

/// Append Bézier segments for an arc from the current point `a` around `c` to `b` (ccw or cw), in mm.
fn arc_to(out: &mut String, a: (f64, f64), b: (f64, f64), c: (f64, f64), ccw: bool) {
    let r = (a.0 - c.0).hypot(a.1 - c.1);
    let a0 = (a.1 - c.1).atan2(a.0 - c.0);
    let a1 = (b.1 - c.1).atan2(b.0 - c.0);
    let tau = std::f64::consts::TAU;
    let mut sweep = if ccw {
        (a1 - a0).rem_euclid(tau)
    } else {
        -(a0 - a1).rem_euclid(tau)
    };
    if sweep.abs() < 1e-12 {
        sweep = if ccw { tau } else { -tau };
    }
    let segs = (sweep.abs() / std::f64::consts::FRAC_PI_2).ceil().max(1.0) as usize;
    let d = sweep / segs as f64;
    let k = 4.0 / 3.0 * (d / 4.0).tan();
    for i in 0..segs {
        let t0 = a0 + d * i as f64;
        let t1 = t0 + d;
        let (s0, c0) = t0.sin_cos();
        let (s1, c1) = t1.sin_cos();
        let p1 = (c.0 + r * (c0 - k * s0), c.1 + r * (s0 + k * c0));
        let p2 = (c.0 + r * (c1 + k * s1), c.1 + r * (s1 - k * c1));
        let p3 = if i + 1 == segs {
            b
        } else {
            (c.0 + r * c1, c.1 + r * s1)
        };
        p(out, p1.0, p1.1);
        p(out, p2.0, p2.1);
        p(out, p3.0, p3.1);
        out.push_str("c\n");
    }
}

fn circle(out: &mut String, cx: f64, cy: f64, r: f64) {
    circle_path(out, cx, cy, r);
    out.push_str("f\n");
}

fn circle_path(out: &mut String, cx: f64, cy: f64, r: f64) {
    let k = KAPPA * r;
    p(out, cx + r, cy);
    out.push_str("m ");
    for (a, b, c) in [
        ((cx + r, cy + k), (cx + k, cy + r), (cx, cy + r)),
        ((cx - k, cy + r), (cx - r, cy + k), (cx - r, cy)),
        ((cx - r, cy - k), (cx - k, cy - r), (cx, cy - r)),
        ((cx + k, cy - r), (cx + r, cy - k), (cx + r, cy)),
    ] {
        p(out, a.0, a.1);
        p(out, b.0, b.1);
        p(out, c.0, c.1);
        out.push_str("c ");
    }
    out.push_str("h ");
}

fn rotp(x: f64, y: f64, deg: f64) -> (f64, f64) {
    let (s, c) = deg.to_radians().sin_cos();
    (x * c - y * s, x * s + y * c)
}

fn stroke_line(out: &mut String, a: (f64, f64), b: (f64, f64), w: f64) {
    n(out, w);
    out.push_str("w ");
    p(out, a.0, a.1);
    out.push_str("m ");
    p(out, b.0, b.1);
    out.push_str("l S\n");
}

fn polygon(out: &mut String, pts: &[(f64, f64)]) {
    for (i, q) in pts.iter().enumerate() {
        p(out, q.0, q.1);
        out.push_str(if i == 0 { "m " } else { "l " });
    }
    out.push_str("h\n");
}

/// Draw a flash of `ap` at `at`.
fn flash(out: &mut String, img: &LayerImage, ap: ApShape, at: Pt) {
    let (x, y) = (mm(at.x), mm(at.y));
    match ap {
        ApShape::Circle(d) => circle(out, x, y, mm(d) / 2.0),
        ApShape::Donut { outer, inner } => {
            circle_path(out, x, y, mm(outer) / 2.0);
            circle_path(out, x, y, mm(inner) / 2.0);
            out.push_str("f*\n");
        }
        ApShape::Rect(w, h) => {
            let (w, h) = (mm(w), mm(h));
            p(out, x - w / 2.0, y - h / 2.0);
            p(out, w, h);
            out.push_str("re f\n");
        }
        ApShape::Obround(w, h) | ApShape::RotObround { w, h, .. } => {
            let rot = match ap {
                ApShape::RotObround { rot, .. } => rot as f64 / 1000.0,
                _ => 0.0,
            };
            let (w, h) = (mm(w), mm(h));
            let (len, width, ang) = if w >= h {
                (w - h, h, rot)
            } else {
                (h - w, w, rot + 90.0)
            };
            let d = rotp(len / 2.0, 0.0, ang);
            stroke_line(out, (x - d.0, y - d.1), (x + d.0, y + d.1), width);
        }
        ApShape::RotRect { w, h, rot } => {
            let (w, h, r) = (mm(w) / 2.0, mm(h) / 2.0, rot as f64 / 1000.0);
            let pts: Vec<(f64, f64)> = [(-w, -h), (w, -h), (w, h), (-w, h)]
                .iter()
                .map(|&(a, b)| {
                    let q = rotp(a, b, r);
                    (x + q.0, y + q.1)
                })
                .collect();
            polygon(out, &pts);
            out.push_str("f\n");
        }
        ApShape::RoundRect { w, h, r, rot } => {
            let (w, h, r, a) = (mm(w) / 2.0, mm(h) / 2.0, mm(r), rot as f64 / 1000.0);
            let t = |u: f64, v: f64| {
                let q = rotp(u, v, a);
                (x + q.0, y + q.1)
            };
            let corners = [
                ((w - r, -h), (w, -h + r), (w - r, -h + r)),
                ((w, h - r), (w - r, h), (w - r, h - r)),
                ((-w + r, h), (-w, h - r), (-w + r, h - r)),
                ((-w, -h + r), (-w + r, -h), (-w + r, -h + r)),
            ];
            let start = t(-w + r, -h);
            p(out, start.0, start.1);
            out.push_str("m ");
            for (s, e, c) in corners {
                let s = t(s.0, s.1);
                p(out, s.0, s.1);
                out.push_str("l ");
                arc_to(out, s, t(e.0, e.1), t(c.0, c.1), true);
            }
            out.push_str("h f\n");
        }
        ApShape::Outline(k) => {
            for c in &img.apertures.outlines[k as usize] {
                let pts: Vec<(f64, f64)> = c.iter().map(|q| (x + mm(q.x), y + mm(q.y))).collect();
                polygon(out, &pts);
            }
            out.push_str("f*\n");
        }
    }
}

fn stroke_width(ap: ApShape) -> f64 {
    match ap {
        ApShape::Circle(d) => mm(d),
        ApShape::Rect(w, h) | ApShape::Obround(w, h) => mm(w.min(h)),
        _ => 0.1,
    }
}

/// Draw every primitive of an image (current fill/stroke colour, round caps/joins).
pub fn draw_image(out: &mut String, img: &LayerImage, filter: impl Fn(&Prim) -> bool) {
    out.push_str("1 J 1 j\n");
    // Clear polarity = paint in the page colour (white) inside a saved graphics state.
    let mut clear = false;
    for pr in img.prims.iter().filter(|p| filter(p)) {
        match pr {
            Prim::Polarity { dark } => {
                if !*dark && !clear {
                    out.push_str("q 1 g 1 G\n");
                    clear = true;
                } else if *dark && clear {
                    out.push_str("Q\n");
                    clear = false;
                }
            }
            Prim::Flash { ap, at, .. } => flash(out, img, img.apertures.list[*ap as usize].0, *at),
            Prim::Line { ap, a, b, .. } => {
                let ap = img.apertures.list[*ap as usize].0;
                if a == b {
                    flash(out, img, ap, *a);
                } else {
                    stroke_line(
                        out,
                        (mm(a.x), mm(a.y)),
                        (mm(b.x), mm(b.y)),
                        stroke_width(ap),
                    );
                }
            }
            Prim::Arc {
                ap,
                start,
                end,
                center,
                ccw,
                ..
            } => {
                n(out, stroke_width(img.apertures.list[*ap as usize].0));
                out.push_str("w ");
                let s = (mm(start.x), mm(start.y));
                p(out, s.0, s.1);
                out.push_str("m\n");
                arc_to(
                    out,
                    s,
                    (mm(end.x), mm(end.y)),
                    (mm(center.x), mm(center.y)),
                    *ccw,
                );
                out.push_str("S\n");
            }
            Prim::Region { pts, .. } => {
                if pts.is_empty() {
                    continue;
                }
                let s = (mm(pts[0].p.x), mm(pts[0].p.y));
                p(out, s.0, s.1);
                out.push_str("m ");
                for i in 0..pts.len() {
                    let v = pts[i];
                    let nx = pts[(i + 1) % pts.len()].p;
                    let (a, b) = ((mm(v.p.x), mm(v.p.y)), (mm(nx.x), mm(nx.y)));
                    match v.arc {
                        None => {
                            p(out, b.0, b.1);
                            out.push_str("l ");
                        }
                        Some((c, ccw)) => arc_to(out, a, b, (mm(c.x), mm(c.y)), ccw),
                    }
                }
                out.push_str("h f\n");
            }
        }
    }
    if clear {
        out.push_str("Q\n");
    }
}

/// Helvetica advance widths (1/1000 em) for ASCII 32..=126 (Adobe AFM metrics).
const HELV: [u16; 95] = [
    278, 278, 355, 556, 556, 889, 667, 191, 333, 333, 389, 584, 278, 333, 278, 278, 556, 556, 556,
    556, 556, 556, 556, 556, 556, 556, 278, 278, 584, 584, 584, 556, 1015, 667, 667, 722, 722, 667,
    611, 778, 722, 278, 500, 667, 556, 833, 722, 778, 667, 778, 722, 667, 611, 722, 667, 944, 667,
    667, 611, 278, 278, 278, 469, 556, 333, 556, 556, 500, 556, 556, 278, 556, 556, 222, 222, 500,
    222, 833, 556, 556, 556, 556, 333, 500, 278, 556, 500, 722, 500, 500, 500, 334, 260, 334, 584,
];

/// WinAnsi (CP-1252) code and Helvetica advance width (1/1000 em, Adobe AFM) of a character; `None` = not in the
/// encoding (written as `?`). ASCII, Latin-1 (U+00A0..U+00FF, the same codes in CP-1252) and a few CP-1252 extras
/// (en / em dash, bullet, euro). `Ω` / `Ω` are not in the encoding – [`winansi`] spells them `Ohm`.
fn winansi_char(c: char) -> Option<(u8, u16)> {
    let u = c as u32;
    if (32..=126).contains(&u) {
        return Some((u as u8, HELV[u as usize - 32]));
    }
    let w = match c {
        '\u{2013}' => return Some((0x96, 556)),
        '\u{2014}' => return Some((0x97, 1000)),
        '\u{2022}' => return Some((0x95, 350)),
        '\u{20ac}' => return Some((0x80, 556)),
        '\u{a0}' => 278,
        '\u{b0}' => 400,
        '\u{b1}' | '\u{d7}' | '\u{f7}' | '\u{ac}' => 584,
        '\u{b2}' | '\u{b3}' | '\u{b9}' => 333,
        '\u{bc}' | '\u{bd}' | '\u{be}' => 834,
        '\u{c0}'..='\u{c5}' | '\u{c8}'..='\u{cb}' | '\u{dd}' | '\u{de}' => 667,
        '\u{c6}' => 1000,
        '\u{c7}' | '\u{d1}' | '\u{d9}'..='\u{dc}' => 722,
        '\u{cc}'..='\u{cf}' | '\u{ec}'..='\u{ef}' => 278,
        '\u{d0}' => 722,
        '\u{d2}'..='\u{d6}' | '\u{d8}' => 778,
        '\u{df}' => 611,
        '\u{e6}' => 889,
        '\u{e7}' | '\u{fd}' | '\u{ff}' => 500,
        '\u{a1}'..='\u{ff}' => 556,
        _ => return None,
    };
    Some((u as u8, w))
}

/// Characters of `s` as WinAnsi (code, width) pairs: `Ω` (U+03A9) and `Ω` (U+2126) become `Ohm`, anything else
/// outside the encoding `?`.
fn winansi(s: &str) -> impl Iterator<Item = (u8, u16)> + '_ {
    s.chars().flat_map(|c| {
        let v: Vec<(u8, u16)> = match c {
            '\u{3a9}' | '\u{2126}' => "Ohm".chars().filter_map(winansi_char).collect(),
            _ => vec![winansi_char(c).unwrap_or((b'?', HELV['?' as usize - 32]))],
        };
        v
    })
}

/// Append `s` as the body of a PDF literal string in WinAnsi: `( ) \\` escaped, codes ≥ 128 as octal escapes.
fn push_pdf_string(out: &mut String, s: &str) {
    for (b, _) in winansi(s) {
        match b {
            b'(' | b')' | b'\\' => {
                out.push('\\');
                out.push(b as char);
            }
            32..=126 => out.push(b as char),
            _ => {
                let _ = write!(out, "\\{b:03o}");
            }
        }
    }
}

/// PDF text string for the document information dictionary: a literal `( … )` for ASCII, else UTF-16BE hex with
/// byte-order mark (text strings are PDFDocEncoding / UTF-16, not the font's WinAnsi).
pub(crate) fn info_string(s: &str) -> String {
    if s.chars().all(|c| (' '..='~').contains(&c)) {
        let mut t = String::from("(");
        push_pdf_string(&mut t, s);
        t.push(')');
        return t;
    }
    let mut t = String::from("<FEFF");
    for u in s.encode_utf16() {
        let _ = write!(t, "{u:04X}");
    }
    t.push('>');
    t
}

/// Text width in mm at `size` mm (Helvetica, WinAnsi as written by [`text`]).
pub fn text_width(s: &str, size: f64) -> f64 {
    winansi(s).map(|(_, w)| w as f64).sum::<f64>() * size / 1000.0
}

/// Show text at (x, y) mm, baseline, left-aligned. WinAnsi (ASCII + Latin-1 + a few CP-1252 extras); others `?`.
pub fn text(out: &mut String, s: &str, x: f64, y: f64, size: f64) {
    out.push_str("BT /F1 ");
    n(out, size);
    out.push_str("Tf ");
    p(out, x, y);
    out.push_str("Td (");
    push_pdf_string(out, s);
    out.push_str(") Tj ET\n");
}

/// Board drawing frame: (min x, min y, width, height) in mm of the outline, never empty.
fn frame(board: &Board) -> (f64, f64, f64, f64) {
    let mut b = board.outline().bbox();
    if b.is_empty() {
        b = board.bbox();
    }
    if b.is_empty() {
        return (0.0, 0.0, 10.0, 10.0);
    }
    let f = |c| crate::geom::nm(c) as f64 / 1e6;
    (
        f(b.min.x),
        f(b.min.y),
        f(b.width()).max(1.0),
        f(b.height()).max(1.0),
    )
}

fn page_for(
    board: &Board,
    title: &str,
    body: impl FnOnce(&mut String, (f64, f64, f64, f64)),
) -> Page {
    let fr = frame(board);
    let (w, h) = (fr.2 + 2.0 * MARGIN, fr.3 + 2.0 * MARGIN + TITLE);
    let mut c = String::new();
    // mm user space, board origin shifted into the margin.
    n(&mut c, PT_PER_MM);
    c.push_str("0 0 ");
    n(&mut c, PT_PER_MM);
    c.push_str("0 0 cm\n0 g\n");
    text(
        &mut c,
        title,
        MARGIN,
        h - MARGIN / 2.0 - TITLE / 2.0,
        TITLE * 0.7,
    );
    c.push_str("q 1 0 0 1 ");
    p(&mut c, MARGIN - fr.0, MARGIN - fr.1);
    c.push_str("cm\n");
    body(&mut c, fr);
    c.push_str("Q\n");
    Page {
        w_mm: w,
        h_mm: h,
        content: c,
    }
}

/// Mechanical layers that carry dimension objects (ascending): [`layer_pages`] adds one page for each, after the
/// Gerber-set layers, so the dimensions reach the documentation / Smart PDF (they are not in the Gerber set).
pub fn dimension_mech_layers(board: &Board) -> Vec<u16> {
    let mut v: Vec<u16> = board
        .dimensions()
        .iter()
        .filter_map(|d| match d.layer {
            tr_model::Layer::Mechanical(m) => Some(m),
            _ => None,
        })
        .collect();
    v.sort_unstable();
    v.dedup();
    v
}

/// The layers of [`layer_pages`] with their Gerber file names, in page order.
fn page_layers(board: &Board) -> Vec<(OutLayer, String)> {
    let mech = dimension_mech_layers(board)
        .into_iter()
        .map(|m| (OutLayer::Mechanical(m), format!("mech_{m}.gbr")));
    crate::gerber_layers(board)
        .into_iter()
        .chain(mech)
        .collect()
}

/// One bookmark per page of a board: the pages of [`layer_pages`] by the layer names of the board, then the assembly
/// drawings of the top and the bottom side. `first` is the page number of the first one.
pub fn board_bookmarks(board: &Board, first: usize) -> Vec<Bookmark> {
    page_layers(board)
        .into_iter()
        .map(|(l, _)| {
            let layer = match l {
                OutLayer::Copper(i) => Layer::Copper(i),
                OutLayer::Mask(s) => Layer::SolderMask(s),
                OutLayer::Paste(s) => Layer::Paste(s),
                OutLayer::Silk(s) => Layer::Overlay(s),
                OutLayer::Profile => return "Board Outline".to_string(),
                OutLayer::DrillMap => Layer::DrillDrawing,
                OutLayer::DrillGuide => Layer::DrillGuide,
                OutLayer::Mechanical(m) => Layer::Mechanical(m),
            };
            board.stackup().layer_name(layer)
        })
        .chain(["Assembly Top".to_string(), "Assembly Bottom".to_string()])
        .enumerate()
        .map(|(i, name)| Bookmark::page(name, first + i))
        .collect()
}

/// One page per output layer (same layers and order as the Gerber set), then one page per mechanical layer that
/// holds dimension objects ([`dimension_mech_layers`]; drawn with the layer's other primitives).
pub fn layer_pages(board: &Board) -> Vec<Page> {
    page_layers(board)
        .into_iter()
        .map(|(l, name)| {
            let img = layer_image(board, l);
            let title = format!("{} - {} ({name})", board.name(), img.file_function);
            page_for(board, &title, |c, _| {
                if l != OutLayer::Profile && l != OutLayer::DrillMap && l != OutLayer::DrillGuide {
                    let prof = layer_image(board, OutLayer::Profile);
                    c.push_str("0.6 G 0.6 g\n");
                    draw_image(c, &prof, |_| true);
                }
                c.push_str("0 G 0 g\n");
                draw_image(c, &img, |_| true);
            })
        })
        .collect()
}

/// Assembly drawing of one side: outline (grey), pads (light grey), silkscreen (black), designators centred on
/// the component origin (Helvetica). The bottom side is drawn mirrored (as seen from below).
pub fn assembly_page(board: &Board, side: Side) -> Page {
    assembly_page_variant(board, side, &crate::assembly::Variant::default())
}

/// [`assembly_page`] for an assembly variant: parts not fitted in `variant` are crossed out (both diagonals of
/// their assembly outline's box) and their designators drawn grey.
pub fn assembly_page_variant(
    board: &Board,
    side: Side,
    variant: &crate::assembly::Variant,
) -> Page {
    let title = format!(
        "{} - Assembly {}",
        board.name(),
        crate::image::side_text(side)
    );
    let li = match side {
        Side::Top => 0,
        Side::Bottom => board.copper_count().saturating_sub(1),
    };
    page_for(board, &title, |c, fr| {
        let mirror = side == Side::Bottom;
        c.push_str("q\n");
        if mirror {
            c.push_str("-1 0 0 1 ");
            n(c, 2.0 * fr.0 + fr.2);
            c.push_str("0 cm\n");
        }
        c.push_str("0.85 g 0.85 G\n");
        draw_image(c, &layer_image(board, OutLayer::Copper(li)), |p| {
            matches!(p, Prim::Flash { pad: Some(_), .. })
        });
        c.push_str("0.5 G 0.5 g\n");
        draw_image(c, &layer_image(board, OutLayer::Profile), |_| true);
        c.push_str("0 G 0 g\n");
        draw_image(c, &layer_image(board, OutLayer::Silk(side)), |_| true);
        c.push_str("0.35 G 0.12 w 1 j\n");
        let outlines = component_outlines(board, side);
        for (_, outline) in &outlines {
            stroke_contour(c, outline);
        }
        // not fitted: cross over the outline box
        let mut crossed = false;
        for (id, outline) in &outlines {
            let Some(comp) = board.components().get(*id) else {
                continue;
            };
            if variant.fitted(comp) {
                continue;
            }
            let b = outline.bbox();
            if b.is_empty() {
                continue;
            }
            if !crossed {
                c.push_str("0.2 G 0.15 w\n");
                crossed = true;
            }
            let f = |v: tr_model::Coord| crate::geom::nm(v) as f64 / 1e6;
            let (x0, y0, x1, y1) = (f(b.min.x), f(b.min.y), f(b.max.x), f(b.max.y));
            p(c, x0, y0);
            c.push_str("m ");
            p(c, x1, y1);
            c.push_str("l ");
            p(c, x0, y1);
            c.push_str("m ");
            p(c, x1, y0);
            c.push_str("l S\n");
        }
        c.push_str("Q\n0 g\n");
        let size = 1.0;
        for comp in board.components().iter().filter(|k| k.side == side) {
            let mut x = crate::geom::nm(comp.position.x) as f64 / 1e6;
            let y = crate::geom::nm(comp.position.y) as f64 / 1e6;
            if mirror {
                x = 2.0 * fr.0 + fr.2 - x;
            }
            let w = text_width(&comp.designator, size);
            let nf = !variant.fitted(comp);
            if nf {
                c.push_str("0.5 g\n");
            }
            text(c, &comp.designator, x - w / 2.0, y - size * 0.35, size);
            if nf {
                c.push_str("0 g\n");
            }
        }
    })
}

/// Margin of the fallback assembly outline around a component's pads (no body outline in the model).
pub const ASSEMBLY_PAD_MARGIN: tr_model::Coord = 25 * tr_model::units::UNITS_PER_MM / 100;

/// Assembly outline per component on `side`: its 3D bodies' projected outlines (tr-model `ComponentBody::outline`,
/// absolute board coordinates) or, when it has none, the bounding box of its pads grown by
/// [`ASSEMBLY_PAD_MARGIN`]. Components without pads or bodies get none.
pub fn component_outlines(
    board: &Board,
    side: Side,
) -> Vec<(tr_model::ComponentId, tr_model::Contour)> {
    use std::collections::HashMap;
    let mut pad_box: HashMap<tr_model::ComponentId, tr_model::Rect> = HashMap::new();
    for p in board.pads().iter() {
        if let Some(c) = p.component {
            let b = p.bbox();
            pad_box
                .entry(c)
                .and_modify(|r| *r = r.union(b))
                .or_insert(b);
        }
    }
    let mut out = Vec::new();
    for comp in board.components().iter().filter(|k| k.side == side) {
        let mut any = false;
        for b in board.bodies_of(comp.id) {
            if b.outline.vertices.len() >= 3 {
                out.push((comp.id, b.outline.clone()));
                any = true;
            }
        }
        if !any {
            if let Some(r) = pad_box.get(&comp.id) {
                out.push((
                    comp.id,
                    tr_model::Contour::rect(r.inflate(ASSEMBLY_PAD_MARGIN)),
                ));
            }
        }
    }
    out
}

/// Stroke a closed contour (arcs flattened at the pad tolerance) with the current stroke settings.
fn stroke_contour(out: &mut String, c: &tr_model::Contour) {
    let pts: Vec<(f64, f64)> = c
        .flatten(crate::pads::ARC_TOL)
        .into_iter()
        .map(|q| (mm(crate::geom::nm(q.x)), mm(crate::geom::nm(q.y))))
        .collect();
    if pts.len() >= 2 {
        polygon(out, &pts);
        out.push_str("S\n");
    }
}

/// Serialise pages into a PDF 1.7 file (Helvetica as `/F1`; Helvetica-Bold `/F2`, Helvetica-Oblique `/F3` and
/// Helvetica-BoldOblique `/F4` for bold / italic schematic fonts, QUEUE Q-020).
pub fn write_pdf(pages: &[Page], title: &str) -> Vec<u8> {
    write_pdf_fonts(pages, title, &[])
}

/// [`write_pdf`] plus embedded TrueType fonts: `fonts[i]` is the page resource `/T<i+1>` on every page (sheet text in
/// the document's own font, QUEUE Q-055).
pub fn write_pdf_fonts(pages: &[Page], title: &str, fonts: &[PdfFont]) -> Vec<u8> {
    write_pdf_resources(pages, title, fonts, &[])
}

/// An embedded raster picture (a sheet image, QUEUE Q-228): 8-bit RGB samples, row by row from the top, and the
/// alpha as a `/SMask` (8-bit gray, 255 = opaque). RefEDA's Smart PDF writes every sheet image this way – an
/// opaque bitmap gets an all-255 mask (measurement "Kind 9", 2026-11-22).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PdfImage {
    pub w: u32,
    pub h: u32,
    /// `w * h * 3` bytes.
    pub rgb: Vec<u8>,
    /// `w * h` bytes.
    pub alpha: Vec<u8>,
}

impl PdfImage {
    /// From straight (not premultiplied) RGBA samples; `None` when the sizes do not match.
    pub fn from_rgba(w: u32, h: u32, rgba: &[u8]) -> Option<PdfImage> {
        let n = (w as usize).checked_mul(h as usize)?;
        if n == 0 || rgba.len() != n.checked_mul(4)? {
            return None;
        }
        let mut rgb = Vec::with_capacity(n * 3);
        let mut alpha = Vec::with_capacity(n);
        for px in rgba.chunks_exact(4) {
            rgb.extend_from_slice(&px[..3]);
            alpha.push(px[3]);
        }
        Some(PdfImage { w, h, rgb, alpha })
    }
}

/// [`write_pdf_fonts`] plus raster pictures: `images[i]` is the page resource `/I<i+1>` on every page (an image
/// XObject drawn in the unit square – the content stream sets the box with `cm` before `/I<n> Do`).
pub fn write_pdf_resources(
    pages: &[Page],
    title: &str,
    fonts: &[PdfFont],
    images: &[PdfImage],
) -> Vec<u8> {
    write_pdf_bookmarks(pages, title, fonts, images, &[])
}

/// [`write_pdf_resources`] plus bookmarks, which a viewer shows next to the pages. Without bookmarks the file is the
/// same, byte for byte.
pub fn write_pdf_bookmarks(
    pages: &[Page],
    title: &str,
    fonts: &[PdfFont],
    images: &[PdfImage],
    bookmarks: &[Bookmark],
) -> Vec<u8> {
    // Objects: 1 catalog, 2 pages, 3 font, 4 info, then (page, content) pairs, then fonts F2..F4, then per embedded
    // font (Type0 font, CID font, descriptor, file, ToUnicode), then per image (image, soft mask), then the bookmarks.
    let mut objs: Vec<Vec<u8>> = Vec::new();
    let kids: Vec<String> = (0..pages.len())
        .map(|i| format!("{} 0 R", 5 + 2 * i))
        .collect();
    let outline_obj = 5 + 2 * pages.len() + 3 + FONT_OBJS * fonts.len() + 2 * images.len();
    let outline = crate::pdf_outline::objects(bookmarks, outline_obj, |page| {
        if page < pages.len() {
            page.checked_mul(2)?.checked_add(5)
        } else {
            None
        }
    });
    objs.push(if outline.is_empty() {
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec()
    } else {
        format!(
            "<< /Type /Catalog /Pages 2 0 R /Outlines {outline_obj} 0 R /PageMode /UseOutlines >>"
        )
        .into_bytes()
    });
    objs.push(
        format!(
            "<< /Type /Pages /Count {} /Kids [{}] >>",
            pages.len(),
            kids.join(" ")
        )
        .into_bytes(),
    );
    objs.push(
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>"
            .to_vec(),
    );
    objs.push(
        format!(
            "<< /Title {} /Producer (Tracetium tr-out) >>",
            info_string(title)
        )
        .into_bytes(),
    );
    let f2 = 5 + 2 * pages.len();
    let t1 = f2 + 3;
    let mut tres = String::new();
    for i in 0..fonts.len() {
        let _ = write!(tres, " /T{} {} 0 R", i + 1, t1 + FONT_OBJS * i);
    }
    let i1 = t1 + FONT_OBJS * fonts.len();
    let mut xres = String::new();
    if !images.is_empty() {
        xres.push_str(" /XObject <<");
        for i in 0..images.len() {
            let _ = write!(xres, " /I{} {} 0 R", i + 1, i1 + 2 * i);
        }
        xres.push_str(" >>");
    }
    for (i, pg) in pages.iter().enumerate() {
        let mut wh = String::new();
        n(&mut wh, pg.w_mm * PT_PER_MM);
        n(&mut wh, pg.h_mm * PT_PER_MM);
        objs.push(format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {}] /Resources << /Font << /F1 3 0 R /F2 {f2} 0 R /F3 {} 0 R /F4 {} 0 R{tres} >>{xres} >> /Contents {} 0 R >>",
            wh.trim_end(),
            f2 + 1,
            f2 + 2,
            6 + 2 * i
        ).into_bytes());
        objs.push(
            format!(
                "<< /Length {} >>\nstream\n{}endstream",
                pg.content.len(),
                pg.content
            )
            .into_bytes(),
        );
    }
    for base in [
        "Helvetica-Bold",
        "Helvetica-Oblique",
        "Helvetica-BoldOblique",
    ] {
        objs.push(
            format!(
                "<< /Type /Font /Subtype /Type1 /BaseFont /{base} /Encoding /WinAnsiEncoding >>"
            )
            .into_bytes(),
        );
    }
    for (i, f) in fonts.iter().enumerate() {
        let o0 = t1 + FONT_OBJS * i;
        let (cid, de, fi, tu) = (o0 + 1, o0 + 2, o0 + 3, o0 + 4);
        objs.push(
            format!(
                "<< /Type /Font /Subtype /Type0 /BaseFont /{} /Encoding /Identity-H /DescendantFonts [{cid} 0 R] /ToUnicode {tu} 0 R >>",
                f.base_name
            )
            .into_bytes(),
        );
        objs.push(
            format!(
                "<< /Type /Font /Subtype /CIDFontType2 /BaseFont /{} /CIDSystemInfo << /Registry (Adobe) /Ordering (Identity) /Supplement 0 >> /FontDescriptor {de} 0 R /DW 0 /W [{}] /CIDToGIDMap /Identity >>",
                f.base_name,
                f.cid_widths()
            )
            .into_bytes(),
        );
        objs.push(
            format!(
                "<< /Type /FontDescriptor /FontName /{} /Flags {} /FontBBox [{} {} {} {}] /ItalicAngle 0 /Ascent {} /Descent {} /CapHeight {} /StemV {} /FontFile2 {fi} 0 R >>",
                f.base_name,
                f.flags,
                f.bbox[0],
                f.bbox[1],
                f.bbox[2],
                f.bbox[3],
                f.ascent,
                f.descent,
                f.cap_height,
                if f.bold { 140 } else { 80 }
            )
            .into_bytes(),
        );
        let (z, filter) = deflate(&f.data);
        let mut o = format!(
            "<< /Length {} /Length1 {}{filter} >>\nstream\n",
            z.len(),
            f.data.len()
        )
        .into_bytes();
        o.extend_from_slice(&z);
        o.extend_from_slice(b"\nendstream");
        objs.push(o);
        let cmap = f.to_unicode();
        objs.push(format!("<< /Length {} >>\nstream\n{cmap}endstream", cmap.len()).into_bytes());
    }
    for (i, im) in images.iter().enumerate() {
        let sm = i1 + 2 * i + 1;
        let (z, filter) = deflate(&im.rgb);
        let mut o = format!(
            "<< /Type /XObject /Subtype /Image /Width {} /Height {} /ColorSpace /DeviceRGB /BitsPerComponent 8 /SMask {sm} 0 R /Length {}{filter} >>\nstream\n",
            im.w,
            im.h,
            z.len()
        )
        .into_bytes();
        o.extend_from_slice(&z);
        o.extend_from_slice(b"\nendstream");
        objs.push(o);
        let (z, filter) = deflate(&im.alpha);
        let mut o = format!(
            "<< /Type /XObject /Subtype /Image /Width {} /Height {} /ColorSpace /DeviceGray /BitsPerComponent 8 /Length {}{filter} >>\nstream\n",
            im.w,
            im.h,
            z.len()
        )
        .into_bytes();
        o.extend_from_slice(&z);
        o.extend_from_slice(b"\nendstream");
        objs.push(o);
    }
    debug_assert!(objs.len() + 1 == outline_obj);
    objs.extend(outline);
    let mut out: Vec<u8> = b"%PDF-1.7\n%\xE2\xE3\xCF\xD3\n".to_vec();
    let mut offs = Vec::with_capacity(objs.len());
    for (i, o) in objs.iter().enumerate() {
        offs.push(out.len());
        out.extend_from_slice(format!("{} 0 obj\n", i + 1).as_bytes());
        out.extend_from_slice(o);
        out.extend_from_slice(b"\nendobj\n");
    }
    let xref = out.len();
    let mut x = format!("xref\n0 {}\n0000000000 65535 f \n", objs.len() + 1);
    for o in offs {
        let _ = writeln!(x, "{o:010} 00000 n ");
    }
    let _ = write!(
        x,
        "trailer\n<< /Size {} /Root 1 0 R /Info 4 0 R >>\nstartxref\n{xref}\n%%EOF\n",
        objs.len() + 1
    );
    out.extend_from_slice(x.as_bytes());
    out
}

/// Zlib-compressed `data` and its `/Filter` entry (stored raw without the `tgz` feature's flate2).
#[cfg(feature = "tgz")]
fn deflate(data: &[u8]) -> (Vec<u8>, &'static str) {
    use std::io::Write as _;
    let mut e = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
    let _ = e.write_all(data);
    match e.finish() {
        Ok(z) => (z, " /Filter /FlateDecode"),
        Err(_) => (data.to_vec(), ""),
    }
}

#[cfg(not(feature = "tgz"))]
fn deflate(data: &[u8]) -> (Vec<u8>, &'static str) {
    (data.to_vec(), "")
}

/// Objects per embedded font in [`write_pdf_resources`]: Type0 font, CID font, descriptor, font file, ToUnicode.
const FONT_OBJS: usize = 5;

/// An embedded TrueType font (Type0 / Identity-H, QUEUE Q-379): the whole font file goes into the PDF, the content
/// stream's text is 2-byte glyph ids ([`PdfFont::push_text`]) set with the face's own advances – the same advances the
/// sheet view lays out – and a ToUnicode map of the glyphs used makes the text extractable.
#[derive(Debug, Clone)]
pub struct PdfFont {
    /// PostScript name (characters outside `A-Za-z0-9-_` dropped).
    pub base_name: String,
    pub data: std::sync::Arc<Vec<u8>>,
    /// Character → (glyph id, advance in 1/1000 em) for every character of the face's Unicode cmap.
    pub glyphs: std::sync::Arc<std::collections::HashMap<char, (u16, u16)>>,
    /// Glyphs [`PdfFont::push_text`] wrote so far: glyph id → (advance, the character it stands for).
    pub used: std::collections::BTreeMap<u16, (u16, char)>,
    pub flags: u32,
    pub bbox: [i32; 4],
    pub ascent: i32,
    pub descent: i32,
    pub cap_height: i32,
    pub bold: bool,
}

/// Unicode character of WinAnsi (CP-1252) code `b` (`None` for the five unassigned codes and controls).
pub fn winansi_decode(b: u8) -> Option<char> {
    const HI: [u16; 32] = [
        0x20ac, 0, 0x201a, 0x0192, 0x201e, 0x2026, 0x2020, 0x2021, 0x02c6, 0x2030, 0x0160, 0x2039,
        0x0152, 0, 0x017d, 0, 0, 0x2018, 0x2019, 0x201c, 0x201d, 0x2022, 0x2013, 0x2014, 0x02dc,
        0x2122, 0x0161, 0x203a, 0x0153, 0, 0x017e, 0x0178,
    ];
    match b {
        32..=126 | 160..=255 => Some(b as char),
        128..=159 => char::from_u32(HI[b as usize - 128] as u32).filter(|c| *c != '\0'),
        _ => None,
    }
}

impl PdfFont {
    /// The PDF font of face `index` in TrueType file `data`; `None` when it is not a single-face TrueType file
    /// (collections / CFF outlines cannot be embedded as `FontFile2`) or its licence forbids embedding
    /// (OS/2 fsType restricted-licence bit).
    pub fn from_ttf(data: std::sync::Arc<Vec<u8>>, index: u32) -> Option<PdfFont> {
        if index != 0 || data.get(0..4) == Some(b"ttcf") {
            return None;
        }
        let face = ttf_parser::Face::parse(&data, 0).ok()?;
        face.tables().glyf?;
        if let Some(os2) = face.tables().os2 {
            if matches!(os2.permissions(), Some(ttf_parser::Permissions::Restricted)) {
                return None;
            }
        }
        let upem = face.units_per_em() as f64;
        let k = 1000.0 / upem;
        let scale = |v: f64| (v * k).round() as i32;
        let mut glyphs = std::collections::HashMap::new();
        if let Some(cmap) = face.tables().cmap {
            for st in cmap.subtables.into_iter().filter(|t| t.is_unicode()) {
                st.codepoints(|cp| {
                    let Some(c) = char::from_u32(cp) else { return };
                    if glyphs.contains_key(&c) {
                        return;
                    }
                    if let Some(g) = st.glyph_index(cp).filter(|g| g.0 != 0) {
                        let a = face.glyph_hor_advance(g).unwrap_or(0) as f64 * k;
                        glyphs.insert(c, (g.0, a.round() as u16));
                    }
                });
            }
        }
        let name = face
            .names()
            .into_iter()
            .find(|n| n.name_id == ttf_parser::name_id::POST_SCRIPT_NAME && n.to_string().is_some())
            .and_then(|n| n.to_string())
            .unwrap_or_else(|| "EmbeddedFont".into());
        let base_name: String = name
            .chars()
            .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
            .collect();
        let bb = face.global_bounding_box();
        let fixed = face.is_monospaced();
        let serif = {
            let l = base_name.to_ascii_lowercase();
            !fixed
                && !l.contains("sans")
                && (l.contains("times")
                    || l.contains("tinos")
                    || l.contains("serif")
                    || l.contains("roman"))
        };
        // PDF font flags: 1 fixed pitch, 2 serif, 32 nonsymbolic
        let flags = 32 | fixed as u32 | (serif as u32) << 1;
        let cap = face
            .capital_height()
            .map(|c| c as f64)
            .unwrap_or(face.ascender() as f64 * 0.7);
        Some(PdfFont {
            base_name: if base_name.is_empty() {
                "EmbeddedFont".into()
            } else {
                base_name
            },
            glyphs: std::sync::Arc::new(glyphs),
            used: Default::default(),
            flags,
            bbox: [
                scale(bb.x_min as f64),
                scale(bb.y_min as f64),
                scale(bb.x_max as f64),
                scale(bb.y_max as f64),
            ],
            ascent: scale(face.ascender() as f64),
            descent: scale(face.descender() as f64),
            cap_height: scale(cap),
            bold: face.is_bold(),
            data,
        })
    }

    /// The glyphs `s` is written with: every character the face has as itself; `Ω` / `Ω` missing from the face
    /// become `Ohm`, any other missing character `?` (left out when the face has no `?` either).
    fn glyph_run(&self, s: &str) -> Vec<(u16, u16, char)> {
        let mut v = Vec::new();
        for c in s.chars() {
            if let Some(&(g, w)) = self.glyphs.get(&c) {
                v.push((g, w, c));
                continue;
            }
            let alt = match c {
                '\u{3a9}' => self.glyphs.get(&'\u{2126}').map(|&(g, w)| vec![(g, w, c)]),
                '\u{2126}' => self.glyphs.get(&'\u{3a9}').map(|&(g, w)| vec![(g, w, c)]),
                _ => None,
            };
            let alt = alt.or_else(|| {
                matches!(c, '\u{3a9}' | '\u{2126}')
                    .then(|| {
                        "Ohm"
                            .chars()
                            .map(|o| self.glyphs.get(&o).map(|&(g, w)| (g, w, o)))
                            .collect::<Option<Vec<_>>>()
                    })
                    .flatten()
            });
            match alt {
                Some(a) => v.extend(a),
                None => v.extend(self.glyphs.get(&'?').map(|&(g, w)| (g, w, '?'))),
            }
        }
        v
    }

    /// Advance of `s` in 1/1000 em as written by [`PdfFont::push_text`] with this font.
    pub fn text_width(&self, s: &str) -> f64 {
        self.glyph_run(s).iter().map(|&(_, w, _)| w as f64).sum()
    }

    /// Append `s` as a PDF hex string of 2-byte glyph ids (`<0041…>`, Identity-H) and remember the glyphs for the
    /// font's widths and ToUnicode map.
    pub fn push_text(&mut self, out: &mut String, s: &str) {
        out.push('<');
        for (g, w, c) in self.glyph_run(s) {
            let _ = write!(out, "{g:04X}");
            self.used.entry(g).or_insert((w, c));
        }
        out.push('>');
    }

    /// The text of a hex string [`PdfFont::push_text`] wrote (with or without the `< >`), through the used glyphs'
    /// characters – what a PDF reader extracts via the ToUnicode map.
    pub fn decode_text(&self, hex: &str) -> String {
        let h: Vec<u8> = hex.bytes().filter(|b| b.is_ascii_hexdigit()).collect();
        h.chunks(4)
            .filter_map(|q| u16::from_str_radix(std::str::from_utf8(q).ok()?, 16).ok())
            .map(|g| self.used.get(&g).map(|&(_, c)| c).unwrap_or('\u{fffd}'))
            .collect()
    }

    /// Glyphs described in the PDF (widths and ToUnicode): the face's glyphs of the WinAnsi characters (the set the
    /// font carried as a simple font before Q-379, so a reader can still look up e.g. every digit's width) plus every
    /// glyph [`PdfFont::push_text`] wrote; the first character seen per glyph.
    fn described(&self) -> std::collections::BTreeMap<u16, (u16, char)> {
        let mut m = self.used.clone();
        for c in (32u8..=255).filter_map(winansi_decode) {
            if let Some(&(g, w)) = self.glyphs.get(&c) {
                m.entry(g).or_insert((w, c));
            }
        }
        m
    }

    /// `/W` array body of the described glyphs (`gid [w]` each).
    fn cid_widths(&self) -> String {
        let mut s = String::new();
        for (g, (w, _)) in &self.described() {
            let _ = write!(s, "{g} [{w}] ");
        }
        s.trim_end().to_string()
    }

    /// ToUnicode CMap of the described glyphs (UTF-16BE, surrogate pairs above the BMP).
    fn to_unicode(&self) -> String {
        let mut s = String::from(
            "/CIDInit /ProcSet findresource begin\n12 dict begin\nbegincmap\n/CIDSystemInfo << /Registry (Adobe) /Ordering (UCS) /Supplement 0 >> def\n/CMapName /Adobe-Identity-UCS def\n/CMapType 2 def\n1 begincodespacerange\n<0000> <FFFF>\nendcodespacerange\n",
        );
        let described = self.described();
        let used: Vec<(&u16, &(u16, char))> = described.iter().collect();
        for chunk in used.chunks(100) {
            let _ = writeln!(s, "{} beginbfchar", chunk.len());
            for (g, (_, c)) in chunk {
                let mut u = [0u16; 2];
                let hex: String = c
                    .encode_utf16(&mut u)
                    .iter()
                    .map(|x| format!("{x:04X}"))
                    .collect();
                let _ = writeln!(s, "<{g:04X}> <{hex}>");
            }
            s.push_str("endbfchar\n");
        }
        s.push_str("endcmap\nCMapName currentdict /CMap defineresource pop\nend\nend\n");
        s
    }
}

/// The text rows of a PDF this writer produced, as a PDF reader extracts them: `(…) Tj` literal strings (WinAnsi)
/// and `<…> Tj` glyph-id strings of the embedded Type0 fonts read through their ToUnicode maps (QUEUE Q-379; a check
/// helper that understands only this writer's own layout).
pub fn written_texts(pdf: &str) -> Vec<String> {
    let obj = |n: &str| {
        let key = format!("\n{n} 0 obj\n");
        pdf.find(&key).map(|i| &pdf[i + key.len()..])
    };
    let after = |s: &str, key: &str| {
        s.find(key).map(|i| {
            s[i + key.len()..]
                .split(' ')
                .next()
                .unwrap_or("")
                .to_string()
        })
    };
    let to_unicode = |res: &str| -> std::collections::HashMap<u16, char> {
        let mut m = std::collections::HashMap::new();
        let cmap = after(pdf, &format!("{res} "))
            .and_then(|o| obj(&o))
            .and_then(|f| after(f.lines().next()?, "/ToUnicode "))
            .and_then(|t| obj(&t))
            .and_then(|c| c.split("endcmap").next());
        for l in cmap.unwrap_or("").lines() {
            let p: Vec<&str> = l.split_whitespace().collect();
            if let [g, u] = p[..] {
                let hex = |v: &str| {
                    v.strip_prefix('<')
                        .and_then(|v| v.strip_suffix('>'))
                        .and_then(|v| u32::from_str_radix(v, 16).ok())
                };
                if let (Some(g), Some(c)) = (hex(g), hex(u).and_then(char::from_u32)) {
                    m.insert(g as u16, c);
                }
            }
        }
        m
    };
    let mut maps: std::collections::HashMap<String, std::collections::HashMap<u16, char>> =
        Default::default();
    let mut out = Vec::new();
    for l in pdf.lines() {
        let Some(body) = l.strip_prefix("BT ").and_then(|b| b.strip_suffix(" Tj ET")) else {
            continue;
        };
        if let (Some(a), true) = (body.rfind(" <"), body.ends_with('>')) {
            let res = l.split(' ').nth(1).unwrap_or("").to_string();
            let map = maps.entry(res.clone()).or_insert_with(|| to_unicode(&res));
            let h = &body[a + 2..body.len() - 1];
            out.push(
                (0..h.len() / 4)
                    .filter_map(|i| u16::from_str_radix(&h[4 * i..4 * i + 4], 16).ok())
                    .map(|g| map.get(&g).copied().unwrap_or('\u{fffd}'))
                    .collect(),
            );
        } else if let (Some(a), true) = (body.find(" Tm ("), body.ends_with(')')) {
            let lit = &body[a + 5..body.len() - 1];
            let mut t = String::new();
            let mut it = lit.chars().peekable();
            while let Some(c) = it.next() {
                if c != '\\' {
                    t.push(c);
                    continue;
                }
                let mut oct = String::new();
                while oct.len() < 3 && it.peek().is_some_and(|d| d.is_digit(8)) {
                    oct.push(it.next().unwrap_or('0'));
                }
                match u8::from_str_radix(&oct, 8) {
                    Ok(b) => t.push(winansi_decode(b).unwrap_or('?')),
                    Err(_) => t.extend(it.next()),
                }
            }
            out.push(t);
        }
    }
    out
}

/// Documentation PDF: every layer, then the top and bottom assembly drawings.
pub fn documentation_pdf(board: &Board) -> Vec<u8> {
    let mut pages = layer_pages(board);
    pages.push(assembly_page(board, Side::Top));
    pages.push(assembly_page(board, Side::Bottom));
    write_pdf_bookmarks(&pages, board.name(), &[], &[], &board_bookmarks(board, 0))
}

// ---------------------------------------------------------------------------------------------------------------
// Documentation tables (run 14): fabrication page (board summary, stack-up, drill table) and BOM pages.

/// A4 portrait (mm), page margin, table font size and row pitch (mm).
const A4: (f64, f64) = (210.0, 297.0);
const TMARGIN: f64 = 15.0;
const TFONT: f64 = 2.8;
const TROW: f64 = 4.2;
/// Horizontal cell padding (mm).
const TPAD: f64 = 1.0;

/// One block of a table document.
pub enum Block {
    /// Section heading.
    Heading(String),
    /// Plain paragraph line.
    Line(String),
    /// Table: column headers with widths (mm; the last column takes the rest of the line) and rows of cells.
    /// Cells wrap at spaces (then anywhere) to the column width; a table split by a page break repeats its header.
    Table {
        columns: Vec<(String, f64)>,
        rows: Vec<Vec<String>>,
    },
}

/// Split `s` into lines no wider than `w` mm at `size` (at spaces; a word longer than the line is cut).
pub fn wrap_text(s: &str, w: f64, size: f64) -> Vec<String> {
    let mut lines: Vec<String> = Vec::new();
    let mut cur = String::new();
    for word in s.split(' ').filter(|x| !x.is_empty()) {
        let cand = if cur.is_empty() {
            word.to_string()
        } else {
            format!("{cur} {word}")
        };
        if text_width(&cand, size) <= w {
            cur = cand;
            continue;
        }
        if !cur.is_empty() {
            lines.push(std::mem::take(&mut cur));
        }
        // the word alone; cut it when it does not fit either
        let mut piece = String::new();
        for ch in word.chars() {
            piece.push(ch);
            if text_width(&piece, size) > w && piece.chars().count() > 1 {
                piece.pop();
                lines.push(std::mem::take(&mut piece));
                piece.push(ch);
            }
        }
        cur = piece;
    }
    if !cur.is_empty() || lines.is_empty() {
        lines.push(cur);
    }
    lines
}

/// Lay `blocks` out on A4 portrait pages titled `title` (+ ` (page k)` from the second page on).
pub fn table_pages(title: &str, blocks: &[Block]) -> Vec<Page> {
    let (pw, ph) = A4;
    let width = pw - 2.0 * TMARGIN;
    let top = ph - TMARGIN - TITLE - 2.0;
    let mut pages: Vec<Page> = Vec::new();
    let mut c = String::new();
    let mut y = top;
    let start = |c: &mut String, k: usize| {
        n(c, PT_PER_MM);
        c.push_str("0 0 ");
        n(c, PT_PER_MM);
        c.push_str("0 0 cm\n0 g\n");
        let t = if k == 0 {
            title.to_string()
        } else {
            format!("{title} (page {})", k + 1)
        };
        text(c, &t, TMARGIN, ph - TMARGIN - TITLE * 0.7, TITLE * 0.7);
        c.push_str("0.3 w 0 G ");
        p(c, TMARGIN, ph - TMARGIN - TITLE - 0.5);
        c.push_str("m ");
        p(c, pw - TMARGIN, ph - TMARGIN - TITLE - 0.5);
        c.push_str("l S\n");
    };
    start(&mut c, 0);
    let flush = |c: &mut String, pages: &mut Vec<Page>| {
        pages.push(Page {
            w_mm: pw,
            h_mm: ph,
            content: std::mem::take(c),
        });
        start(c, pages.len());
    };
    let bottom = TMARGIN;
    for b in blocks {
        match b {
            Block::Heading(h) => {
                // a heading needs room for itself and two rows below it
                if y - 3.0 * TROW < bottom {
                    flush(&mut c, &mut pages);
                    y = top;
                }
                y -= TROW * 1.4;
                text(&mut c, h, TMARGIN, y + 0.8, TFONT * 1.25);
                y -= 0.6;
            }
            Block::Line(l) => {
                for line in wrap_text(l, width, TFONT) {
                    if y - TROW < bottom {
                        flush(&mut c, &mut pages);
                        y = top;
                    }
                    y -= TROW;
                    text(&mut c, &line, TMARGIN, y + 1.2, TFONT);
                }
            }
            Block::Table { columns, rows } => {
                let mut xs = Vec::with_capacity(columns.len());
                let mut x = TMARGIN;
                let mut ws = Vec::with_capacity(columns.len());
                for (i, (_, w)) in columns.iter().enumerate() {
                    xs.push(x);
                    let w = if i + 1 == columns.len() {
                        (TMARGIN + width - x).max(5.0)
                    } else {
                        *w
                    };
                    ws.push(w);
                    x += w;
                }
                let header = |c: &mut String, y: &mut f64| {
                    *y -= TROW;
                    c.push_str("0.88 g ");
                    p(c, TMARGIN, *y);
                    p(c, width, TROW);
                    c.push_str("re f 0 g\n");
                    for (i, (h, _)) in columns.iter().enumerate() {
                        let mut h = h.clone();
                        while text_width(&h, TFONT) > ws[i] - 2.0 * TPAD && h.pop().is_some() {}
                        text(c, &h, xs[i] + TPAD, *y + 1.2, TFONT);
                    }
                };
                if y - 2.0 * TROW < bottom {
                    flush(&mut c, &mut pages);
                    y = top;
                }
                header(&mut c, &mut y);
                for row in rows {
                    let cells: Vec<Vec<String>> = (0..columns.len())
                        .map(|i| {
                            wrap_text(
                                row.get(i).map(String::as_str).unwrap_or(""),
                                ws[i] - 2.0 * TPAD,
                                TFONT,
                            )
                        })
                        .collect();
                    let k = cells.iter().map(Vec::len).max().unwrap_or(1).max(1);
                    let mut done = 0;
                    while done < k {
                        if y - TROW < bottom {
                            flush(&mut c, &mut pages);
                            y = top;
                            header(&mut c, &mut y);
                        }
                        // as many lines of this row as fit on the page
                        let fit = (((y - bottom) / TROW).floor() as usize)
                            .max(1)
                            .min(k - done);
                        for (i, cell) in cells.iter().enumerate() {
                            for (j, line) in cell.iter().enumerate().skip(done).take(fit) {
                                let ly = y - (j - done + 1) as f64 * TROW + 1.2;
                                text(&mut c, line, xs[i] + TPAD, ly, TFONT);
                            }
                        }
                        y -= fit as f64 * TROW;
                        done += fit;
                        c.push_str("0.1 w 0.6 G ");
                        p(&mut c, TMARGIN, y);
                        c.push_str("m ");
                        p(&mut c, TMARGIN + width, y);
                        c.push_str("l S 0 G\n");
                    }
                }
                y -= TROW * 0.5;
            }
        }
    }
    pages.push(Page {
        w_mm: pw,
        h_mm: ph,
        content: c,
    });
    pages
}

/// mm with 3 decimals from nm (exact integer rounding, half away from zero).
fn mm3(v: Nm) -> String {
    let q = (v.abs() + 500) / 1000;
    let sign = if v < 0 && q != 0 { "-" } else { "" };
    format!("{sign}{}.{:03}", q / 1000, q % 1000)
}

/// Fabrication page(s): board summary (outline size, thickness, copper layers, holes), the stack-up table and the
/// drill table (one row per drill file and tool – the same tools as the Excellon files and the drill map).
pub fn fabrication_pages(board: &Board) -> Vec<Page> {
    use crate::excellon::{drill_sets, DrillFunc, Hit, Span};
    use tr_model::{CopperKind, DielectricKind, StackEntry};
    let st = board.stackup();
    let mut blocks = vec![Block::Heading("Board".into())];
    let ob = board.outline().bbox();
    if !ob.is_empty() {
        blocks.push(Block::Line(format!(
            "Outline {} x {} mm",
            mm3(crate::geom::nm(ob.width())),
            mm3(crate::geom::nm(ob.height()))
        )));
    }
    blocks.push(Block::Line(format!(
        "Thickness {} mm, {} copper layers",
        mm3(crate::geom::nm(st.thickness())),
        board.copper_count()
    )));
    let mut rows = Vec::new();
    for e in &st.entries {
        rows.push(match e {
            StackEntry::Copper {
                index,
                name,
                kind,
                thickness,
                plane_net,
            } => vec![
                format!("L{}", index + 1),
                name.clone(),
                match kind {
                    CopperKind::Signal => "Copper (signal)".to_string(),
                    CopperKind::Plane => match plane_net {
                        Some(n) => format!("Copper (plane {n})"),
                        None => "Copper (plane)".to_string(),
                    },
                },
                mm3(crate::geom::nm(*thickness)),
                String::new(),
                String::new(),
            ],
            StackEntry::Dielectric {
                name,
                kind,
                thickness,
                dk,
                material,
                ..
            } => vec![
                String::new(),
                name.clone(),
                match kind {
                    DielectricKind::Core => "Core",
                    DielectricKind::Prepreg => "Prepreg",
                    DielectricKind::SolderMask => "Solder mask",
                    DielectricKind::Overlay => "Overlay",
                    DielectricKind::Other => "Dielectric",
                }
                .to_string(),
                mm3(crate::geom::nm(*thickness)),
                if *dk > 0.0 {
                    format!("{dk:.2}")
                } else {
                    String::new()
                },
                material.clone(),
            ],
        });
    }
    blocks.push(Block::Heading("Stack-up (top to bottom)".into()));
    blocks.push(Block::Table {
        columns: [
            ("Layer", 14.0),
            ("Name", 46.0),
            ("Type", 40.0),
            ("Thickness mm", 24.0),
            ("Dk", 14.0),
            ("Material", 0.0),
        ]
        .iter()
        .map(|(h, w)| (h.to_string(), *w))
        .collect(),
        rows,
    });
    let mut rows = Vec::new();
    let (mut holes, mut slots) = (0usize, 0usize);
    for set in drill_sets(board) {
        let (a, b) = set.span.layers(board.copper_count());
        let span = match set.span {
            Span::Pth => format!("PTH L{a}-L{b}"),
            Span::Npth => "NPTH".to_string(),
            Span::Blind(..) => format!("Blind L{a}-L{b}"),
            Span::Buried(..) => format!("Buried L{a}-L{b}"),
        };
        for ((d, f), hits) in &set.tools {
            let s = hits.iter().filter(|h| matches!(h, Hit::Slot(..))).count();
            holes += hits.len() - s;
            slots += s;
            rows.push(vec![
                span.clone(),
                mm3(*d),
                match f {
                    DrillFunc::ViaDrill => "Via",
                    DrillFunc::ComponentDrill => "Component",
                    DrillFunc::MechanicalDrill => "Mechanical",
                }
                .to_string(),
                (hits.len() - s).to_string(),
                s.to_string(),
                set.span.file_name(),
            ]);
        }
    }
    blocks.push(Block::Heading("Drill table".into()));
    blocks.push(Block::Line(format!("{holes} holes, {slots} slots")));
    blocks.push(Block::Table {
        columns: [
            ("Span", 34.0),
            ("Diameter mm", 24.0),
            ("Function", 28.0),
            ("Holes", 18.0),
            ("Slots", 18.0),
            ("File", 0.0),
        ]
        .iter()
        .map(|(h, w)| (h.to_string(), *w))
        .collect(),
        rows,
    });
    table_pages(&format!("{} - Fabrication", board.name()), &blocks)
}

/// BOM pages: the lines of [`crate::assembly::bom_lines`] for `variant` (fitted first), designators wrapped.
pub fn bom_pages(board: &Board, variant: &crate::assembly::Variant) -> Vec<Page> {
    let lines = crate::assembly::bom_lines(board, variant);
    let fitted: usize = lines
        .iter()
        .filter(|l| l.fitted)
        .map(|l| l.designators.len())
        .sum();
    let total: usize = lines.iter().map(|l| l.designators.len()).sum();
    let rows = lines
        .iter()
        .enumerate()
        .map(|(i, l)| {
            vec![
                (i + 1).to_string(),
                l.designators.len().to_string(),
                l.value.clone(),
                l.footprint.clone(),
                if l.fitted { "Yes" } else { "No" }.to_string(),
                l.designators.join(", "),
            ]
        })
        .collect();
    let blocks = vec![
        Block::Line(format!(
            "{} lines, {total} parts, {fitted} fitted, {} not fitted",
            lines.len(),
            total - fitted
        )),
        Block::Table {
            columns: [
                ("Line", 10.0),
                ("Qty", 10.0),
                ("Value", 40.0),
                ("Footprint", 36.0),
                ("Fitted", 12.0),
                ("Designators", 0.0),
            ]
            .iter()
            .map(|(h, w)| (h.to_string(), *w))
            .collect(),
            rows,
        },
    ];
    table_pages(&format!("{} - Bill of materials", board.name()), &blocks)
}

/// [`documentation_pdf`] for an assembly variant (not-fitted parts crossed out on the assembly pages) plus the
/// fabrication page(s) and the BOM pages of `variant`.
pub fn documentation_pdf_variant(board: &Board, variant: &crate::assembly::Variant) -> Vec<u8> {
    let mut pages = layer_pages(board);
    pages.push(assembly_page_variant(board, Side::Top, variant));
    pages.push(assembly_page_variant(board, Side::Bottom, variant));
    let mut marks = board_bookmarks(board, 0);
    marks.push(Bookmark::page("Fabrication", pages.len()));
    pages.extend(fabrication_pages(board));
    marks.push(Bookmark::page("Bill of Materials", pages.len()));
    pages.extend(bom_pages(board, variant));
    write_pdf_bookmarks(&pages, board.name(), &[], &[], &marks)
}

#[cfg(test)]
mod t {
    use super::*;

    #[test]
    fn image_xobject_with_soft_mask() {
        let rgba = [255, 0, 0, 128, 0, 0, 255, 255];
        let im = PdfImage::from_rgba(2, 1, &rgba).expect("sizes match");
        assert_eq!(im.rgb, vec![255, 0, 0, 0, 0, 255]);
        assert_eq!(im.alpha, vec![128, 255]);
        assert!(PdfImage::from_rgba(2, 2, &rgba).is_none());
        assert!(PdfImage::from_rgba(0, 0, &[]).is_none());
        let page = Page {
            w_mm: 10.0,
            h_mm: 10.0,
            content: "q 5 0 0 5 1 1 cm /I1 Do Q\n".into(),
        };
        let pdf = write_pdf_resources(&[page], "img", &[], &[im]);
        let txt = String::from_utf8_lossy(&pdf);
        // objects: 1..4, page 5, content 6, F2..F4 7..9, image 10, mask 11
        assert!(txt.contains("/XObject << /I1 10 0 R >>"), "{txt}");
        assert!(txt.contains("/Subtype /Image /Width 2 /Height 1 /ColorSpace /DeviceRGB /BitsPerComponent 8 /SMask 11 0 R"));
        assert!(txt.contains("/Width 2 /Height 1 /ColorSpace /DeviceGray /BitsPerComponent 8"));
        assert!(txt.contains("trailer\n<< /Size 12 "));
        // no images: the page resources are unchanged
        let plain = write_pdf_fonts(
            &[Page {
                w_mm: 10.0,
                h_mm: 10.0,
                content: String::new(),
            }],
            "x",
            &[],
        );
        assert!(!String::from_utf8_lossy(&plain).contains("/XObject"));
    }

    #[test]
    fn numbers_and_text() {
        let mut s = String::new();
        n(&mut s, 1.0);
        n(&mut s, -0.00004);
        n(&mut s, 2.83464567);
        n(&mut s, -12.05);
        n(&mut s, 0.0001);
        assert_eq!(s, "1 0 2.8346 -12.05 0.0001 ");
        assert!((text_width("R1", 1.0) - (0.722 + 0.556)).abs() < 1e-9);
        let mut s = String::new();
        text(&mut s, "a(b)\u{e9}", 1.0, 2.0, 3.0);
        assert_eq!(s, "BT /F1 3 Tf 1 2 Td (a\\(b\\)\\351) Tj ET\n");
    }

    #[test]
    fn quarter_arc_bezier() {
        let mut s = String::new();
        arc_to(&mut s, (1.0, 0.0), (0.0, 1.0), (0.0, 0.0), true);
        assert_eq!(s, "1 0.5523 0.5523 1 0 1 c\n");
    }

    #[test]
    fn xref_offsets_point_at_objects() {
        let pdf = write_pdf(
            &[Page {
                w_mm: 10.0,
                h_mm: 10.0,
                content: "0 0 1 1 re f\n".into(),
            }],
            "t",
        );
        let find = |from: usize, needle: &[u8]| {
            pdf[from..]
                .windows(needle.len())
                .position(|w| w == needle)
                .map(|i| i + from)
        };
        let sx = find(0, b"startxref\n").unwrap();
        let tail = std::str::from_utf8(&pdf[sx + 10..]).unwrap();
        let off: usize = tail.lines().next().unwrap().parse().unwrap();
        // 4 fixed + (page, content) + the bold / oblique fonts F2..F4 (QUEUE Q-020)
        assert!(pdf[off..].starts_with(b"xref\n0 10\n"));
        let text = String::from_utf8_lossy(&pdf);
        assert!(text.contains("/F2 7 0 R /F3 8 0 R /F4 9 0 R"));
        assert!(text
            .contains("9 0 obj\n<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica-BoldOblique"));
        let table = std::str::from_utf8(&pdf[off..]).unwrap();
        for (i, line) in table.lines().skip(3).take(9).enumerate() {
            let o: usize = line[..10].parse().unwrap();
            assert!(
                pdf[o..].starts_with(format!("{} 0 obj", i + 1).as_bytes()),
                "obj {}",
                i + 1
            );
        }
    }
}
