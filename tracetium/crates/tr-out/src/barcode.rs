//! Barcode texts (`Font::Barcode`) as bars: **Code 39** and **Code 128**, written from the public symbology
//! definitions (ISO/IEC 16388 Code 39, ISO/IEC 15417 Code 128 – character tables, start / stop, mod-103 check).
//!
//! Without `Text::barcode` (tr-model 0.9.0, `None` on every board read today) the geometry is this lane convention;
//! with it see [`Sym`] / [`bars_sym`]:
//! - module (narrow bar) width = `Text::stroke_width`, bar height = `Text::height`;
//! - Code 39: wide = 3 × narrow, inter-character gap = 1 narrow module, `*` start / stop added, no check
//!   character, lower case letters encoded as upper case;
//! - Code 128: subsets A, B and C (C for digit runs of ≥ 4 at the start / end or ≥ 6 inside, A for control
//!   characters, B otherwise; SHIFT for a single character of the other letter subset),
//!   mod-103 check character, stop pattern incl. the final 2-module bar;
//! - the anchor (`Text::position`) is the lower-left corner of the first bar; no quiet zone, no human-readable
//!   line (with parameters: [`text_line`]); rotation about the anchor and mirroring like stroke text.
//!
//! Bars are returned as rectangles in board coordinates (4 corners each), drawn as regions by the layer images.

use crate::geom::{Nm, Pt};

/// Supported symbologies (the `Font::Barcode::kind` string, case-insensitive, `-` / `_` / space ignored).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Code39,
    Code128,
}

impl Kind {
    pub fn parse(s: &str) -> Option<Kind> {
        let k: String = s
            .chars()
            .filter(|c| !matches!(c, '-' | '_' | ' '))
            .map(|c| c.to_ascii_lowercase())
            .collect();
        match k.as_str() {
            "code39" | "c39" | "3of9" => Some(Kind::Code39),
            "code128" | "c128" => Some(Kind::Code128),
            _ => None,
        }
    }
}

/// Why a barcode could not be drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fail {
    BadChar,
    Empty,
    NoSize,
}

/// Code 39 characters in table order and their 9 elements (bar, space, bar, …), `1` = wide.
const C39: [(char, &str); 44] = [
    ('0', "000110100"),
    ('1', "100100001"),
    ('2', "001100001"),
    ('3', "101100000"),
    ('4', "000110001"),
    ('5', "100110000"),
    ('6', "001110000"),
    ('7', "000100101"),
    ('8', "100100100"),
    ('9', "001100100"),
    ('A', "100001001"),
    ('B', "001001001"),
    ('C', "101001000"),
    ('D', "000011001"),
    ('E', "100011000"),
    ('F', "001011000"),
    ('G', "000001101"),
    ('H', "100001100"),
    ('I', "001001100"),
    ('J', "000011100"),
    ('K', "100000011"),
    ('L', "001000011"),
    ('M', "101000010"),
    ('N', "000010011"),
    ('O', "100010010"),
    ('P', "001010010"),
    ('Q', "000000111"),
    ('R', "100000110"),
    ('S', "001000110"),
    ('T', "000010110"),
    ('U', "110000001"),
    ('V', "011000001"),
    ('W', "111000000"),
    ('X', "010010001"),
    ('Y', "110010000"),
    ('Z', "011010000"),
    ('-', "010000101"),
    ('.', "110000100"),
    (' ', "011000100"),
    ('$', "010101000"),
    ('/', "010100010"),
    ('+', "010001010"),
    ('%', "000101010"),
    ('*', "010010100"),
];

/// Code 128 symbol values 0..=105: bar / space widths in modules (6 elements, 11 modules).
const C128: [&[u8; 6]; 106] = [
    b"212222", b"222122", b"222221", b"121223", b"121322", b"131222", b"122213", b"122312",
    b"132212", b"221213", b"221312", b"231212", b"112232", b"122132", b"122231", b"113222",
    b"123122", b"123221", b"223211", b"221132", b"221231", b"213212", b"223112", b"312131",
    b"311222", b"321122", b"321221", b"312212", b"322112", b"322211", b"212123", b"212321",
    b"232121", b"111323", b"131123", b"131321", b"112313", b"132113", b"132311", b"211313",
    b"231113", b"231311", b"112133", b"112331", b"132131", b"113123", b"113321", b"133121",
    b"313121", b"211331", b"231131", b"213113", b"213311", b"213131", b"311123", b"311321",
    b"331121", b"312113", b"312311", b"332111", b"314111", b"221411", b"431111", b"111224",
    b"111422", b"121124", b"121421", b"141122", b"141221", b"112214", b"112412", b"122114",
    b"122411", b"142112", b"142211", b"241211", b"221114", b"413111", b"241112", b"134111",
    b"111242", b"121142", b"121241", b"114212", b"124112", b"124211", b"411212", b"421112",
    b"421211", b"212141", b"214121", b"412121", b"111143", b"111341", b"131141", b"114113",
    b"114311", b"411113", b"411311", b"113141", b"114131", b"311141", b"411131", b"211412",
    b"211214", b"211232",
];
const C128_STOP: &[u8; 7] = b"2331112";
const SHIFT: u8 = 98;
const CODE_C: u8 = 99;
const CODE_B: u8 = 100;
const CODE_A: u8 = 101;
const START_A: u8 = 103;
const START_B: u8 = 104;
const START_C: u8 = 105;

/// Module sequence: element widths in modules, alternating bar / space, starting and ending with a bar.
pub fn modules(kind: Kind, text: &str) -> Result<Vec<u8>, Fail> {
    if text.is_empty() {
        return Err(Fail::Empty);
    }
    match kind {
        Kind::Code39 => code39(text),
        Kind::Code128 => Ok(code128_widths(&code128_values(text)?)),
    }
}

fn code39(text: &str) -> Result<Vec<u8>, Fail> {
    if text.contains('*') {
        return Err(Fail::BadChar); // `*` is start / stop only
    }
    let pat = |c: char| C39.iter().find(|e| e.0 == c).map(|e| e.1);
    let mut out = Vec::with_capacity((text.len() + 2) * 10);
    let chars = std::iter::once('*')
        .chain(text.chars().map(|c| c.to_ascii_uppercase()))
        .chain(std::iter::once('*'));
    for (i, c) in chars.enumerate() {
        let p = pat(c).ok_or(Fail::BadChar)?;
        if i > 0 {
            out.push(1); // inter-character gap (a space)
        }
        out.extend(p.bytes().map(|b| if b == b'1' { 3 } else { 1 }));
    }
    Ok(out)
}

/// Code 128 symbol values incl. start and check character (no stop). Every ASCII character (0..=127) encodes:
/// subset C for digit runs (≥ 4 at the start / end, ≥ 6 inside), B by default, A for control characters
/// (0..=31). A single character of the other letter subset is taken with SHIFT, two or more in a row latch with
/// CODE A / CODE B. Not used: FNC1..4 (GS1 / extended ASCII).
pub fn code128_values(text: &str) -> Result<Vec<u8>, Fail> {
    #[derive(Clone, Copy, PartialEq)]
    enum Set {
        A,
        B,
        C,
    }
    let b: Vec<u8> = text.bytes().collect();
    if text.is_empty() {
        return Err(Fail::Empty);
    }
    if !text.is_ascii() || b.iter().any(|&c| c > 127) {
        return Err(Fail::BadChar);
    }
    let needs_a = |c: u8| c < 32;
    let needs_b = |c: u8| c >= 96;
    // the letter subset a run starting at `i` prefers: the first character that only one subset holds decides
    let prefer = |i: usize| -> Set {
        match b[i..].iter().find(|&&c| needs_a(c) || needs_b(c)) {
            Some(&c) if needs_a(c) => Set::A,
            _ => Set::B,
        }
    };
    let val = |set: Set, c: u8| -> u8 {
        match set {
            Set::A if c < 32 => c + 64,
            _ => c - 32,
        }
    };
    let digit_run = |i: usize| b[i..].iter().take_while(|c| c.is_ascii_digit()).count();
    let mut v = Vec::with_capacity(b.len() + 3);
    let lead = digit_run(0);
    let mut set = if lead >= 4 || (lead == b.len() && lead % 2 == 0) {
        Set::C
    } else {
        prefer(0)
    };
    v.push(match set {
        Set::A => START_A,
        Set::B => START_B,
        Set::C => START_C,
    });
    let mut i = 0;
    while i < b.len() {
        if set == Set::C {
            if i + 1 < b.len() && b[i].is_ascii_digit() && b[i + 1].is_ascii_digit() {
                v.push((b[i] - b'0') * 10 + (b[i + 1] - b'0'));
                i += 2;
                continue;
            }
            set = prefer(i);
            v.push(if set == Set::A { CODE_A } else { CODE_B });
            continue;
        }
        let r = digit_run(i);
        let at_end = i + r == b.len();
        if (r >= 4 && at_end) || r >= 6 {
            if r % 2 == 1 {
                v.push(b[i] - b' ');
                i += 1;
            }
            v.push(CODE_C);
            set = Set::C;
            continue;
        }
        let c = b[i];
        let other = match set {
            Set::A if needs_b(c) => Some(Set::B),
            Set::B if needs_a(c) => Some(Set::A),
            _ => None,
        };
        if let Some(o) = other {
            let wants_o = |c: u8| if o == Set::A { needs_a(c) } else { needs_b(c) };
            if b.get(i + 1).is_some_and(|&n| wants_o(n)) {
                // latch: CODE A (101) in B, CODE B (100) in A
                v.push(if o == Set::A { CODE_A } else { CODE_B });
                set = o;
            } else {
                v.push(SHIFT);
                v.push(val(o, c));
                i += 1;
                continue;
            }
        }
        v.push(val(set, c));
        i += 1;
    }
    let sum: u32 = v[0] as u32
        + v[1..]
            .iter()
            .enumerate()
            .map(|(k, &x)| (k as u32 + 1) * x as u32)
            .sum::<u32>();
    v.push((sum % 103) as u8);
    Ok(v)
}

fn code128_widths(values: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(values.len() * 6 + 7);
    for &x in values {
        out.extend(C128[x as usize].iter().map(|d| d - b'0'));
    }
    out.extend(C128_STOP.iter().map(|d| d - b'0'));
    out
}

/// Bars of a barcode text in board coordinates: one rectangle (4 corners, counter-clockwise before mirroring)
/// per bar.
pub fn bars(
    kind: Kind,
    text: &str,
    anchor: Pt,
    module: Nm,
    height: Nm,
    rotation: f64,
    mirrored: bool,
) -> Result<Vec<[Pt; 4]>, Fail> {
    if module <= 0 || height <= 0 {
        return Err(Fail::NoSize);
    }
    let m = modules(kind, text)?;
    let (c, s) = crate::font::cos_sin(rotation);
    let sx = if mirrored { -1.0 } else { 1.0 };
    let place = |lx: Nm, ly: Nm| -> Pt {
        let x = sx * lx as f64;
        let y = ly as f64;
        Pt::new(
            anchor.x + (x * c - y * s).round() as Nm,
            anchor.y + (x * s + y * c).round() as Nm,
        )
    };
    let mut out = Vec::with_capacity(m.len() / 2 + 1);
    let mut x: Nm = 0;
    for (k, &w) in m.iter().enumerate() {
        let w = w as Nm * module;
        if k % 2 == 0 {
            let q = [
                place(x, 0),
                place(x + w, 0),
                place(x + w, height),
                place(x, height),
            ];
            out.push(q);
        }
        x += w;
    }
    Ok(out)
}

/// Symbol geometry from tr-model 0.9.0 [`tr_model::BarcodeParams`] (MODEL_REQUESTS #25, DESIGN §6c). Lane convention
/// where the model leaves it open (UNVERIFIED against RefEDA output):
/// - the anchor is the lower-left corner of the **symbol box incl. margins**; bars start at `(mx, my)`;
/// - bar height = `full_height − 2·my` (fallback `Text::height`);
/// - `ByMinWidth`: module = `module_width` (fallback `Text::stroke_width`); `ByFullWidth` with `full_width`: the bars
///   fill `full_width − 2·mx` exactly (fractional module, edges rounded to the nm);
/// - inverted: the box minus the bars is drawn – margin blocks plus the spaces, all rectangles, so no clear
///   polarity is needed and nothing else on the layer is erased.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sym {
    /// Module width in nm (f64: `ByFullWidth` gives a fractional module).
    pub module: f64,
    pub bar_height: Nm,
    pub margin: (Nm, Nm),
    pub inverted: bool,
}

impl Sym {
    /// Geometry of a text: `params` from the model, `stroke` / `height` the text's own values (fallbacks).
    /// `n_modules` is the symbol width in modules (needed for `ByFullWidth`).
    pub fn from_params(p: &tr_model::BarcodeParams, stroke: Nm, height: Nm, n_modules: u32) -> Sym {
        use crate::geom::nm;
        let mx = nm(p.margin.0).max(0);
        let my = nm(p.margin.1).max(0);
        let bar_height = match p.full_height {
            Some(h) => nm(h) - 2 * my,
            None => height,
        };
        let by_min = p.module_width.map(nm).unwrap_or(stroke) as f64;
        let module = match (p.render, p.full_width) {
            (tr_model::BarcodeRender::ByFullWidth, Some(fw)) if n_modules > 0 => {
                (nm(fw) - 2 * mx) as f64 / n_modules as f64
            }
            _ => by_min,
        };
        Sym {
            module,
            bar_height,
            margin: (mx, my),
            inverted: p.inverted,
        }
    }
}

/// Like [`bars`], with the geometry given by `sym` (anchor = lower-left of the box incl. margins).
pub fn bars_sym(
    kind: Kind,
    text: &str,
    anchor: Pt,
    sym: Sym,
    rotation: f64,
    mirrored: bool,
) -> Result<Vec<[Pt; 4]>, Fail> {
    if !sym.module.is_finite() || sym.module <= 0.0 || sym.bar_height <= 0 {
        return Err(Fail::NoSize);
    }
    let m = modules(kind, text)?;
    let (c, s) = crate::font::cos_sin(rotation);
    let sx = if mirrored { -1.0 } else { 1.0 };
    let place = |lx: f64, ly: f64| -> Pt {
        let x = sx * lx;
        Pt::new(
            anchor.x + (x * c - ly * s).round() as Nm,
            anchor.y + (x * s + ly * c).round() as Nm,
        )
    };
    let (mx, my) = (sym.margin.0 as f64, sym.margin.1 as f64);
    let (y0, y1) = (my, my + sym.bar_height as f64);
    let rect = |xa: f64, ya: f64, xb: f64, yb: f64| -> [Pt; 4] {
        [place(xa, ya), place(xb, ya), place(xb, yb), place(xa, yb)]
    };
    let total: u32 = m.iter().map(|&w| w as u32).sum();
    let edge = |k: u32| mx + (k as f64 * sym.module).round();
    let mut out = Vec::with_capacity(m.len() / 2 + 5);
    let mut k = 0u32;
    for (i, &w) in m.iter().enumerate() {
        let bar = i % 2 == 0;
        if bar != sym.inverted {
            out.push(rect(edge(k), y0, edge(k + w as u32), y1));
        }
        k += w as u32;
    }
    if sym.inverted {
        let x1 = edge(total) + mx;
        if mx > 0.0 {
            out.push(rect(0.0, y0, mx, y1));
            out.push(rect(edge(total), y0, x1, y1));
        }
        if my > 0.0 {
            out.push(rect(0.0, 0.0, x1, y0));
            out.push(rect(0.0, y1, x1, y1 + my));
        }
    }
    Ok(out)
}

/// Human-readable line of a symbol with `BarcodeParams::show_text` (lane convention, UNVERIFIED against RefEDA
/// output – DESIGN §6e):
/// - drawn with the stroke font **below** the symbol box (the bars and the box are unchanged, so the line never
///   overlaps bars, margins or inverted tiles), dark also for inverted symbols;
/// - text height `h = max(bar_height / 5, 8 modules)`, stroke `h / 8`, gap `h / 4` between the box bottom and the
///   top of the ink; centred on the box width (`2·mx + n·module`);
/// - rotation / mirroring about the symbol anchor exactly like the bars.
///
/// Returns the laid-out strokes and the stroke width (nm).
pub fn text_line(
    text: &str,
    anchor: Pt,
    sym: Sym,
    n_modules: u32,
    rotation: f64,
    mirrored: bool,
) -> (crate::font::Laid, Nm) {
    let module = if sym.module.is_finite() {
        sym.module.max(0.0)
    } else {
        0.0
    };
    let h = ((sym.bar_height.max(0) as f64 / 5.0).max(8.0 * module)).round() as Nm;
    if h <= 0 || text.is_empty() {
        return (crate::font::Laid::default(), 0);
    }
    let w = (h as f64 / 8.0).round().max(1.0) as Nm;
    let gap = (h as f64 / 4.0).round();
    let box_w = 2.0 * sym.margin.0 as f64 + (n_modules as f64 * module).round();
    let (tw, _) = crate::font::box_size(text, h, w);
    let lx = ((box_w - tw as f64) / 2.0).round();
    let ly = -gap - h as f64;
    let (c, s) = crate::font::cos_sin(rotation);
    let x = if mirrored { -lx } else { lx };
    let a = Pt::new(
        anchor.x + (x * c - ly * s).round() as Nm,
        anchor.y + (x * s + ly * c).round() as Nm,
    );
    (crate::font::layout(text, a, h, w, rotation, mirrored), w)
}

#[cfg(test)]
mod t {
    use super::*;

    fn bits(m: &[u8]) -> String {
        m.iter()
            .enumerate()
            .map(|(k, &w)| (if k % 2 == 0 { "1" } else { "0" }).repeat(w as usize))
            .collect()
    }

    #[test]
    fn tables_are_well_formed() {
        for (c, p) in C39 {
            assert_eq!(p.bytes().filter(|b| *b == b'1').count(), 3, "{c}");
            // two of the five bars and one of the four spaces are wide – except `$ / + %` (three wide spaces)
            let bars_wide = p.bytes().step_by(2).filter(|b| *b == b'1').count();
            let want = if "$/+%".contains(c) { 0 } else { 2 };
            assert_eq!(bars_wide, want, "{c}");
        }
        for (i, p) in C128.iter().enumerate() {
            let sum: u32 = p.iter().map(|d| (d - b'0') as u32).sum();
            assert_eq!(sum, 11, "{i}");
            // even parity of bar modules
            let bars: u32 = p.iter().step_by(2).map(|d| (d - b'0') as u32).sum();
            assert_eq!(bars % 2, 0, "{i}");
        }
        let mut all: Vec<_> = C128.iter().collect();
        all.sort();
        all.dedup();
        assert_eq!(all.len(), 106);
    }

    #[test]
    fn code39_known() {
        // `*` = n w n n w n w n n
        let m = modules(Kind::Code39, "A").unwrap();
        assert_eq!(&bits(&m)[..15], "100010111011101");
        assert_eq!(m.len(), 3 * 9 + 2);
        assert_eq!(modules(Kind::Code39, "a"), modules(Kind::Code39, "A"));
        assert_eq!(modules(Kind::Code39, "A*B"), Err(Fail::BadChar));
        assert_eq!(modules(Kind::Code39, "Ä"), Err(Fail::BadChar));
    }

    #[test]
    fn code128_known() {
        // Start B, P J J 1 2 3 C: 104 + 48·1 + 42·2 + 42·3 + 17·4 + 18·5 + 19·6 + 35·7 = 879 ≡ 55 (mod 103).
        let v = code128_values("PJJ123C").unwrap();
        assert_eq!(v[0], START_B);
        assert_eq!(&v[1..8], &[48, 42, 42, 17, 18, 19, 35]);
        assert_eq!(*v.last().unwrap(), 55);
        // all digits, even → start C, pairs
        assert_eq!(
            code128_values("1234").unwrap(),
            vec![START_C, 12, 34, (105 + 12 + 68) % 103]
        );
        // odd digit run at the end: one digit in B, then C
        let v = code128_values("AB12345").unwrap();
        assert_eq!(&v[..6], &[START_B, 33, 34, 17, CODE_C, 23]);
        assert_eq!(v[6], 45);
        // leading digits then letters: C then B
        let v = code128_values("1234AB").unwrap();
        assert_eq!(&v[..5], &[START_C, 12, 34, CODE_B, 33]);
        // DEL is in B (95); non-ASCII stays unencodable
        assert_eq!(
            code128_values("a\u{7f}").unwrap(),
            vec![START_B, 65, 95, 50]
        );
        assert_eq!(code128_values("Ä"), Err(Fail::BadChar));
        // subset A: one control character in B → SHIFT; leading control characters → start A
        let v = code128_values("ab\tc").unwrap();
        assert_eq!(&v[..6], &[START_B, 65, 66, SHIFT, 9 + 64, 67]);
        // upper case + control only: A holds both, no SHIFT needed
        let v = code128_values("AB\tC").unwrap();
        assert_eq!(&v[..5], &[START_A, 33, 34, 9 + 64, 35]);
        let v = code128_values("\u{1}\u{2}AB").unwrap();
        assert_eq!(&v[..5], &[START_A, 65, 66, 33, 34]);
        // two in a row latch (CODE A in B, CODE B in A); one lower case letter in A → SHIFT
        let v = code128_values("ab\u{1}\u{2}cd").unwrap();
        assert_eq!(&v[..9], &[START_B, 65, 66, CODE_A, 65, 66, CODE_B, 67, 68]);
        let v = code128_values("\u{1}a\u{2}").unwrap();
        assert_eq!(&v[..5], &[START_A, 65, SHIFT, 65, 66]);
        // digits after a control run: C, then back to A for the next control character
        let v = code128_values("\u{1}123456\u{2}").unwrap();
        assert_eq!(&v[..7], &[START_A, 65, CODE_C, 12, 34, 56, CODE_A]);
        assert_eq!(v[7], 66);
        let m = modules(Kind::Code128, "PJJ123C").unwrap();
        assert!(bits(&m).starts_with("11010010000"));
        assert!(bits(&m).ends_with("1100011101011"));
    }

    #[test]
    fn geometry() {
        let q = bars(
            Kind::Code128,
            "1234",
            Pt::new(1000, 2000),
            100,
            5000,
            0.0,
            false,
        )
        .unwrap();
        assert_eq!(
            q[0],
            [
                Pt::new(1000, 2000),
                Pt::new(1200, 2000),
                Pt::new(1200, 7000),
                Pt::new(1000, 7000)
            ]
        );
        let total = (4 * 11 + 13) as Nm * 100;
        assert_eq!(q.last().unwrap()[1].x, 1000 + total);
        let r = bars(Kind::Code128, "1234", Pt::new(0, 0), 100, 5000, 90.0, false).unwrap();
        assert_eq!(r[0][1], Pt::new(0, 200));
        let mi = bars(Kind::Code128, "1234", Pt::new(0, 0), 100, 5000, 0.0, true).unwrap();
        assert_eq!(mi[0][1], Pt::new(-200, 0));
        assert_eq!(
            bars(Kind::Code39, "1", Pt::new(0, 0), 0, 5, 0.0, false),
            Err(Fail::NoSize)
        );
        assert_eq!(Kind::parse("Code 128"), Some(Kind::Code128));
        assert_eq!(Kind::parse("CODE_39"), Some(Kind::Code39));
        assert_eq!(Kind::parse("QR"), None);
    }

    fn area(q: &[Pt; 4]) -> i128 {
        let mut a: i128 = 0;
        for i in 0..4 {
            let (p, r) = (q[i], q[(i + 1) % 4]);
            a += p.x as i128 * r.y as i128 - r.x as i128 * p.y as i128;
        }
        a.abs() / 2
    }

    fn sym(module: f64, h: Nm, margin: (Nm, Nm), inverted: bool) -> Sym {
        Sym {
            module,
            bar_height: h,
            margin,
            inverted,
        }
    }

    #[test]
    fn sym_without_margins_equals_the_convention() {
        for (k, txt) in [(Kind::Code39, "AB-12"), (Kind::Code128, "Lot 0042")] {
            for (rot, mir) in [(0.0, false), (90.0, true), (33.0, false)] {
                let a = bars(k, txt, Pt::new(5_000, -7_000), 250_000, 4_000_000, rot, mir).unwrap();
                let b = bars_sym(
                    k,
                    txt,
                    Pt::new(5_000, -7_000),
                    sym(250_000.0, 4_000_000, (0, 0), false),
                    rot,
                    mir,
                )
                .unwrap();
                assert_eq!(a, b, "{txt} {rot} {mir}");
            }
        }
    }

    #[test]
    fn params_margins_full_width_and_inversion() {
        use tr_model::{BarcodeParams, BarcodeRender};
        let n: u32 = modules(Kind::Code128, "ES-2")
            .unwrap()
            .iter()
            .map(|&w| w as u32)
            .sum();
        let mm = tr_model::units::mm;
        let mut p = BarcodeParams {
            module_width: Some(mm(0.3)),
            full_width: Some(mm(30.0)),
            full_height: Some(mm(8.0)),
            margin: (mm(2.0), mm(1.0)),
            inverted: false,
            show_text: false,
            render: BarcodeRender::ByMinWidth,
        };
        // by min width: module 0.3 mm, bars 6 mm high, start at (2, 1) mm
        let sm = Sym::from_params(&p, 1, 1, n);
        assert_eq!(sm, sym(300_000.0, 6_000_000, (2_000_000, 1_000_000), false));
        let q = bars_sym(Kind::Code128, "ES-2", Pt::new(0, 0), sm, 0.0, false).unwrap();
        assert_eq!(q[0][0], Pt::new(2_000_000, 1_000_000));
        let right = q.iter().map(|r| r[1].x).max().unwrap();
        assert_eq!(right, 2_000_000 + n as Nm * 300_000);
        // by full width: the bars fill 30 − 2·2 = 26 mm exactly
        p.render = BarcodeRender::ByFullWidth;
        let sf = Sym::from_params(&p, 1, 1, n);
        let q = bars_sym(Kind::Code128, "ES-2", Pt::new(0, 0), sf, 0.0, false).unwrap();
        let right = q.iter().map(|r| r[1].x).max().unwrap();
        assert_eq!(right, 28_000_000);
        // full width without the value falls back to the min width
        let mut p2 = p.clone();
        p2.full_width = None;
        assert_eq!(Sym::from_params(&p2, 1, 1, n).module, 300_000.0);
        // no module width: stroke width; no full height: text height
        let p3 = BarcodeParams::default();
        assert_eq!(
            Sym::from_params(&p3, 123, 4_567, n),
            sym(123.0, 4_567, (0, 0), false)
        );
        // inverted: bars + knock-out tile the 30 × 8 mm box without overlap
        p.inverted = true;
        let si = Sym::from_params(&p, 1, 1, n);
        let dark = bars_sym(Kind::Code128, "ES-2", Pt::new(0, 0), sf, 0.0, false).unwrap();
        let inv = bars_sym(Kind::Code128, "ES-2", Pt::new(0, 0), si, 0.0, false).unwrap();
        let total: i128 = dark.iter().chain(&inv).map(area).sum();
        assert_eq!(total, 30_000_000i128 * 8_000_000);
        let (lo, hi) = inv.iter().flatten().fold(
            (Pt::new(Nm::MAX, Nm::MAX), Pt::new(Nm::MIN, Nm::MIN)),
            |(l, h), p| {
                (
                    Pt::new(l.x.min(p.x), l.y.min(p.y)),
                    Pt::new(h.x.max(p.x), h.y.max(p.y)),
                )
            },
        );
        assert_eq!((lo, hi), (Pt::new(0, 0), Pt::new(30_000_000, 8_000_000)));
        // degenerate: margins eat the full height
        p.full_height = Some(mm(2.0));
        let sd = Sym::from_params(&p, 1, 1, n);
        assert_eq!(
            bars_sym(Kind::Code128, "ES-2", Pt::new(0, 0), sd, 0.0, false),
            Err(Fail::NoSize)
        );
    }

    #[test]
    fn text_line_below_box_and_flip_consistent() {
        let a = Pt::new(1_000_000, 2_000_000);
        let sym = sym(250_000.0, 5_000_000, (500_000, 400_000), false);
        let (top, w) = text_line("AB12", a, sym, 100, 0.0, false);
        assert!(w > 0 && !top.strokes.is_empty());
        // all ink below the box bottom (anchor y), centred on the box (2·0.5 + 100·0.25 = 26 mm wide)
        let ys = top.strokes.iter().flatten().map(|p| p.y);
        assert!(ys.max().unwrap() + w / 2 < a.y);
        let xs: Vec<Nm> = top.strokes.iter().flatten().map(|p| p.x).collect();
        let c = (xs.iter().min().unwrap() + xs.iter().max().unwrap()) / 2;
        assert!((c - (a.x + 13_000_000)).abs() < 200_000, "{c}");
        // mirrored = mirror image about the anchor's vertical
        for rot in [0.0, 90.0, 45.0] {
            let (m, _) = text_line("AB12", a, sym, 100, rot, true);
            let (t, _) = text_line("AB12", a, sym, 100, -rot, false);
            for (pm, pt) in m.strokes.iter().flatten().zip(t.strokes.iter().flatten()) {
                assert!(
                    (pm.x - (2 * a.x - pt.x)).abs() <= 2 && (pm.y - pt.y).abs() <= 2,
                    "{rot}"
                );
            }
        }
        // degenerate sizes give nothing
        assert!(text_line(
            "A",
            a,
            Sym {
                module: f64::NAN,
                bar_height: 0,
                ..sym
            },
            10,
            0.0,
            false
        )
        .0
        .strokes
        .is_empty());
    }
}
