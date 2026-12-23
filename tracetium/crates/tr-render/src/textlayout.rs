//! Sheet text layout in sheet units (QUEUE Q-229, spec `docs/features/Q-229-sheet-text.md` in the project folder).
//!
//! The layout of a text – where its lines break, where each line starts and where its baseline lies – is computed
//! here in sheet mil from the font file's own advance widths, never from the screen. So a text frame breaks its lines
//! the same way at every zoom, on the screen, in the PDF and in hit tests (RefEDA measurement Kind 7: breaks and clip
//! are identical at 4 zooms and in the Smart PDF).
//!
//! Measured geometry (RefEDA, Kind 7, Times New Roman 10 and Arial 20; ±1 mil):
//! - em (the glyph scale) = 8.98 mil × the font size (Times 10 = 89.8 mil, Arial 20 = 179.7 mil);
//! - first baseline 0.89–0.90 em below the frame top (taken as [`FIRST_BASELINE_EM`]), line pitch 1.111 em, also for
//!   explicit `~1` breaks;
//! - no inner margin with the default `TextMargin_Frac=5`; Left = glyph origin on the frame's left edge, Centre = the
//!   line without its trailing space centred on the frame centre, Right = that line ending on the right edge;
//! - WordWrap: greedy at the full frame width, the space at a break stays at the end of the line, a word wider than the
//!   frame is broken at character level;
//! - ClipToRect: the frame rectangle clips geometrically – lines are never dropped from the layout.
//!
//! Kerning is not applied: the measured breaks and the line starts of centred and right-aligned rows that fit their
//! frame match the plain advance sums of the metric-compatible faces (tests `text_layout.rs`). Known deviation: the
//! reference's Smart PDF places every glyph on its device grid with hinted advances (e.g. "R0" = 32/27 em instead of
//! 31.5/27), so a long unwrapped line there is ≈ 0.5 % wider than the plain advance sum – not reproduced (hinting is
//! device dependent; the on-screen widths of the reference are UNVERIFIED).
//!
//! No egui here: drawing (Ph2), the PDF (Ph4) and the label anchors (Ph4) take their positions from this module.

use std::collections::HashMap;

/// Glyph scale in sheet mil per point of font size (measured: Times 10 = 89.8 mil, Arial 20 = 179.7 mil).
pub const EM_MIL_PER_POINT: f64 = 8.98;
/// First baseline below the top of a text frame, in em (measured 0.891 em Times 10, 0.899 em Arial 20).
pub const FIRST_BASELINE_EM: f64 = 0.895;
/// Distance of two baselines in em (measured 99.8 mil Times 10, 199.6 mil Arial 20).
pub const LINE_PITCH_EM: f64 = 1.111;

/// The em (glyph scale) of a font size in sheet mil.
pub fn em_mil(size_pt: f64) -> f64 {
    EM_MIL_PER_POINT * size_pt
}

/// Horizontal metrics of one font face, in font units (from the font file: `hmtx`, `cmap`, `hhea`).
#[derive(Debug, Clone)]
pub struct FaceMetrics {
    units_per_em: f64,
    advances: HashMap<char, u16>,
    /// Ink extent of each glyph that has an outline: (y_min, y_max) above the baseline, font units.
    ink: HashMap<char, (i16, i16)>,
    missing: u16,
    /// `hhea` ascender / descender (descender is positive here), font units.
    ascender: f64,
    descender: f64,
}

impl FaceMetrics {
    /// Metrics of the face `index` of a font file; `None` when the file cannot be parsed.
    pub fn from_ttf(data: &[u8], index: u32) -> Option<FaceMetrics> {
        let face = ttf_parser::Face::parse(data, index).ok()?;
        let mut advances = HashMap::new();
        let mut ink = HashMap::new();
        if let Some(cmap) = face.tables().cmap {
            for sub in cmap.subtables {
                if !sub.is_unicode() {
                    continue;
                }
                sub.codepoints(|cp| {
                    if let Some(c) = char::from_u32(cp) {
                        if advances.contains_key(&c) {
                            return;
                        }
                        if let Some(g) = sub.glyph_index(cp) {
                            if let Some(a) = face.glyph_hor_advance(g) {
                                advances.insert(c, a);
                            }
                            if let Some(b) = face.glyph_bounding_box(g) {
                                ink.insert(c, (b.y_min, b.y_max));
                            }
                        }
                    }
                });
            }
        }
        let missing = face.glyph_hor_advance(ttf_parser::GlyphId(0)).unwrap_or(0);
        Some(FaceMetrics {
            units_per_em: face.units_per_em().max(1) as f64,
            advances,
            ink,
            missing,
            ascender: face.ascender() as f64,
            descender: -(face.descender() as f64),
        })
    }

    /// Advance width of one character in em (the missing-glyph advance for a character the face lacks; a tab is
    /// one space).
    pub fn advance_em(&self, c: char) -> f64 {
        let c = if c == '\t' { ' ' } else { c };
        let a = self.advances.get(&c).copied().unwrap_or(self.missing);
        a as f64 / self.units_per_em
    }

    /// Width of a string in em (plain advance sum, no kerning).
    pub fn width_em(&self, s: &str) -> f64 {
        s.chars().map(|c| self.advance_em(c)).sum()
    }

    /// Vertical ink extent of a string in em: (lowest, highest) glyph outline point relative to the baseline (y up);
    /// `None` when no character has ink (spaces only). Decides whether a frame's clip cuts a line (QUEUE Q-229).
    pub fn ink_em(&self, s: &str) -> Option<(f64, f64)> {
        let mut r: Option<(i16, i16)> = None;
        for c in s.chars() {
            if let Some(&(lo, hi)) = self.ink.get(&c) {
                r = Some(r.map_or((lo, hi), |(a, b)| (a.min(lo), b.max(hi))));
            }
        }
        r.map(|(lo, hi)| (lo as f64 / self.units_per_em, hi as f64 / self.units_per_em))
    }

    /// Ascender of the face in em (`hhea`).
    pub fn ascender_em(&self) -> f64 {
        self.ascender / self.units_per_em
    }

    /// Descender of the face in em, positive (`hhea`).
    pub fn descender_em(&self) -> f64 {
        self.descender / self.units_per_em
    }
}

/// Horizontal alignment of the lines of a text frame (record `Alignment`: no key = Centre, 1 = Left, 2 = Right).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HAlign {
    Left,
    Centre,
    Right,
}

impl HAlign {
    /// The alignment of a text frame's stored `Alignment` value (absent = 0 = Centre).
    pub fn from_record(v: i64) -> HAlign {
        match v {
            1 => HAlign::Left,
            2 => HAlign::Right,
            _ => HAlign::Centre,
        }
    }
}

/// A text frame in sheet mil (y grows upwards, as on the sheet).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Frame {
    pub left: f64,
    pub bottom: f64,
    pub right: f64,
    pub top: f64,
    pub align: HAlign,
    /// WordWrap: lines break at the frame width.
    pub wrap: bool,
    /// ClipToRect: the frame rectangle clips the drawn text.
    pub clip: bool,
    /// Inner margin in mil (0 for the default `TextMargin_Frac=5`, see [`frame_margin_mil`]).
    pub margin: f64,
}

/// The inner margin of a text frame from its stored `TextMargin` (10-mil units) and `TextMargin_Frac`.
///
/// Measured: the default `TextMargin=0, TextMargin_Frac=5` gives NO visible margin (Kind 7), so that value is 0. What
/// other values mean is UNVERIFIED; they keep the reading of the record as 10-mil units + 1/100000 fraction (as
/// before Q-229), without the former 5-mil minimum.
pub fn frame_margin_mil(text_margin: i64, text_margin_frac: i64) -> f64 {
    if text_margin == 0 && text_margin_frac == 5 {
        return 0.0;
    }
    (10.0 * text_margin as f64 + 10.0 * text_margin_frac as f64 / 100_000.0).max(0.0)
}

/// Rectangle in sheet mil.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MilRect {
    pub left: f64,
    pub bottom: f64,
    pub right: f64,
    pub top: f64,
}

/// One laid-out line.
#[derive(Debug, Clone, PartialEq)]
pub struct Line {
    /// The characters of the line, a trailing space at a wrap break included (as RefEDA keeps it).
    pub text: String,
    /// Glyph origin of the first character, sheet mil.
    pub x0: f64,
    /// Baseline, sheet mil.
    pub baseline: f64,
    /// Advance width of the line without trailing spaces, sheet mil.
    pub width: f64,
}

/// A laid-out text.
#[derive(Debug, Clone, PartialEq)]
pub struct Layout {
    /// Glyph scale in mil.
    pub em: f64,
    pub lines: Vec<Line>,
    /// Clip rectangle (ClipToRect) – applied when drawing; lines are never left out of the layout.
    pub clip: Option<MilRect>,
}

/// The hard lines of a stored text: `~1` (stored line break), CRLF, CR and LF all break.
pub fn hard_lines(text: &str) -> Vec<String> {
    let t = text
        .replace("~1", "\n")
        .replace("\r\n", "\n")
        .replace('\r', "\n");
    t.split('\n').map(str::to_string).collect()
}

/// Greedy wrap of one hard line at `width_em` (the frame width in em). The space at a break stays at the end of the
/// line; a word that does not fit after the line's content opens a new line; a word wider than the whole width is
/// broken at character level (at least one character per line).
pub fn wrap_line(m: &FaceMetrics, line: &str, width_em: f64) -> Vec<String> {
    // words with their trailing spaces: "The " "quick " … (leading spaces form a word of their own)
    let mut words: Vec<String> = Vec::new();
    let mut cur = String::new();
    let mut in_space = false;
    for c in line.chars() {
        let sp = c == ' ';
        if !sp && in_space {
            words.push(std::mem::take(&mut cur));
        }
        in_space = sp;
        cur.push(c);
    }
    if !cur.is_empty() || words.is_empty() {
        words.push(cur);
    }
    const EPS: f64 = 1e-9;
    let mut out = Vec::new();
    let mut ln = String::new();
    let mut ln_w = 0.0; // width of `ln` including its trailing spaces
    for w in words {
        let body = w.trim_end_matches(' ');
        let body_w = m.width_em(body);
        let full_w = m.width_em(&w);
        if ln.is_empty() || ln_w + body_w <= width_em + EPS {
            if !ln.is_empty() || body_w <= width_em + EPS {
                ln.push_str(&w);
                ln_w += full_w;
                continue;
            }
        } else {
            out.push(std::mem::take(&mut ln));
            ln_w = 0.0;
            if body_w <= width_em + EPS {
                ln.push_str(&w);
                ln_w = full_w;
                continue;
            }
        }
        // a word wider than the whole width: character level
        let mut rest: Vec<char> = w.chars().collect();
        while !rest.is_empty() {
            let rest_body: String = rest.iter().collect::<String>();
            if m.width_em(rest_body.trim_end_matches(' ')) <= width_em + EPS {
                ln_w = m.width_em(&rest_body);
                ln = rest_body;
                break;
            }
            let mut acc = 0.0;
            let mut n = 0;
            for c in &rest {
                let a = m.advance_em(*c);
                if n > 0 && acc + a > width_em + EPS {
                    break;
                }
                acc += a;
                n += 1;
            }
            out.push(rest[..n].iter().collect());
            rest.drain(..n);
        }
    }
    if !ln.is_empty() || out.is_empty() {
        out.push(ln);
    }
    out
}

/// Layout of a text frame's text (`size_pt` = the font size of the frame's font).
pub fn layout_frame(m: &FaceMetrics, size_pt: f64, text: &str, f: &Frame) -> Layout {
    let em = em_mil(size_pt);
    let (left, right) = (
        f.left.min(f.right) + f.margin,
        f.left.max(f.right) - f.margin,
    );
    let top = f.top.max(f.bottom) - f.margin;
    let width_em = ((right - left) / em).max(0.0);
    let mut texts = Vec::new();
    for hl in hard_lines(text) {
        if f.wrap {
            texts.extend(wrap_line(m, &hl, width_em));
        } else {
            texts.push(hl);
        }
    }
    let first = top - FIRST_BASELINE_EM * em;
    let lines = texts
        .into_iter()
        .enumerate()
        .map(|(i, text)| {
            let width = m.width_em(text.trim_end_matches(' ')) * em;
            let x0 = match f.align {
                HAlign::Left => left,
                HAlign::Centre => (left + right) / 2.0 - width / 2.0,
                HAlign::Right => right - width,
            };
            Line {
                text,
                x0,
                baseline: first - i as f64 * LINE_PITCH_EM * em,
                width,
            }
        })
        .collect();
    Layout {
        em,
        lines,
        clip: f.clip.then_some(MilRect {
            left: f.left.min(f.right),
            bottom: f.bottom.min(f.top),
            right: f.left.max(f.right),
            top: f.top.max(f.bottom),
        }),
    }
}
