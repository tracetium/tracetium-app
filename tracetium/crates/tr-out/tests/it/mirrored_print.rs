//! The bottom-side assembly print is drawn mirrored (as seen from below): pads, including a through pad with its
//! hole, land at the mirrored place with the layer, and the designator text moves with its part but stays readable
//! (never drawn mirrored). The top side is the unmirrored control.
//!
//! The page content stream is interpreted (q / Q / cm, path operators, BT / Td / Tf / Tj) so the test checks where
//! things land on the printed page, not how the writer builds the stream.

use tr_model::{mm, Board, Hole, Layer, PadShape, Point, Rect, Side};
use tr_out::pdf::{assembly_page, text_width, Page};

const PT_PER_MM: f64 = 72.0 / 25.4;
const MARGIN: f64 = 10.0;
const W: f64 = 40.0;
const H: f64 = 30.0;

type M = [f64; 6];

fn mul(a: M, b: M) -> M {
    // a then b (PDF: new CTM = a × CTM)
    [
        a[0] * b[0] + a[1] * b[2],
        a[0] * b[1] + a[1] * b[3],
        a[2] * b[0] + a[3] * b[2],
        a[2] * b[1] + a[3] * b[3],
        a[4] * b[0] + a[5] * b[2] + b[4],
        a[4] * b[1] + a[5] * b[3] + b[5],
    ]
}

fn apply(m: M, x: f64, y: f64) -> (f64, f64) {
    (
        (m[0] * x + m[2] * y + m[4]) / PT_PER_MM,
        (m[1] * x + m[3] * y + m[5]) / PT_PER_MM,
    )
}

#[derive(Debug)]
struct Shape {
    min: (f64, f64),
    max: (f64, f64),
}

impl Shape {
    fn center(&self) -> (f64, f64) {
        (
            (self.min.0 + self.max.0) / 2.0,
            (self.min.1 + self.max.1) / 2.0,
        )
    }
    fn size(&self) -> (f64, f64) {
        (self.max.0 - self.min.0, self.max.1 - self.min.1)
    }
}

#[derive(Debug)]
struct Text {
    s: String,
    at: (f64, f64),
    size: f64,
    /// Determinant sign of the text's CTM: negative = drawn mirrored.
    det: f64,
}

enum Tok {
    Num(f64),
    Str(String),
    Op(String),
}

fn tokens(c: &str) -> Vec<Tok> {
    let b = c.as_bytes();
    let mut i = 0;
    let mut out = Vec::new();
    while i < b.len() {
        let ch = b[i];
        if ch.is_ascii_whitespace() {
            i += 1;
        } else if ch == b'(' {
            let mut depth = 1;
            let mut s = Vec::new();
            i += 1;
            while i < b.len() && depth > 0 {
                match b[i] {
                    b'\\' if i + 1 < b.len() => {
                        s.push(b[i + 1]);
                        i += 2;
                        continue;
                    }
                    b'(' => depth += 1,
                    b')' => depth -= 1,
                    _ => {}
                }
                if depth > 0 {
                    s.push(b[i]);
                }
                i += 1;
            }
            out.push(Tok::Str(String::from_utf8_lossy(&s).into_owned()));
        } else if ch == b'<' {
            let end = c[i..].find('>').map(|e| i + e).unwrap_or(b.len());
            let hex: Vec<u8> = c.as_bytes()[i + 1..end]
                .chunks(2)
                .filter_map(|p| u8::from_str_radix(std::str::from_utf8(p).ok()?, 16).ok())
                .collect();
            out.push(Tok::Str(String::from_utf8_lossy(&hex).into_owned()));
            i = end + 1;
        } else {
            let start = i;
            while i < b.len() && !b[i].is_ascii_whitespace() && b[i] != b'(' && b[i] != b'<' {
                i += 1;
            }
            let w = &c[start..i];
            match w.parse::<f64>() {
                Ok(v) => out.push(Tok::Num(v)),
                Err(_) => out.push(Tok::Op(w.to_string())),
            }
        }
    }
    out
}

/// Painted shapes (bbox per painted path, page mm) and shown texts of a page.
fn interpret(p: &Page) -> (Vec<Shape>, Vec<Text>) {
    let mut ctm: M = [1.0, 0.0, 0.0, 1.0, 0.0, 0.0];
    let mut stack: Vec<M> = Vec::new();
    let mut nums: Vec<f64> = Vec::new();
    let mut strs: Vec<String> = Vec::new();
    let mut path: Vec<(f64, f64)> = Vec::new();
    let mut shapes = Vec::new();
    let mut texts = Vec::new();
    let (mut tpos, mut tsize) = ((0.0, 0.0), 0.0);
    for t in tokens(&p.content) {
        match t {
            Tok::Num(v) => nums.push(v),
            Tok::Str(s) => strs.push(s),
            Tok::Op(op) => {
                let k = nums.len();
                match op.as_str() {
                    "q" => stack.push(ctm),
                    "Q" => ctm = stack.pop().unwrap_or(ctm),
                    "cm" if k >= 6 => {
                        let m = [
                            nums[k - 6],
                            nums[k - 5],
                            nums[k - 4],
                            nums[k - 3],
                            nums[k - 2],
                            nums[k - 1],
                        ];
                        ctm = mul(m, ctm);
                    }
                    "m" | "l" if k >= 2 => path.push(apply(ctm, nums[k - 2], nums[k - 1])),
                    "c" if k >= 6 => {
                        for j in 0..3 {
                            path.push(apply(ctm, nums[k - 6 + 2 * j], nums[k - 5 + 2 * j]));
                        }
                    }
                    "re" if k >= 4 => {
                        let (x, y, w, h) = (nums[k - 4], nums[k - 3], nums[k - 2], nums[k - 1]);
                        for (a, b) in [(x, y), (x + w, y), (x + w, y + h), (x, y + h)] {
                            path.push(apply(ctm, a, b));
                        }
                    }
                    "f" | "f*" | "F" | "S" | "s" | "B" | "B*" | "b" | "b*" | "n" => {
                        if !path.is_empty() && op != "n" {
                            let mut s = Shape {
                                min: (f64::MAX, f64::MAX),
                                max: (f64::MIN, f64::MIN),
                            };
                            for &(x, y) in &path {
                                s.min = (s.min.0.min(x), s.min.1.min(y));
                                s.max = (s.max.0.max(x), s.max.1.max(y));
                            }
                            shapes.push(s);
                        }
                        path.clear();
                    }
                    "BT" => tpos = (0.0, 0.0),
                    "Tf" if k >= 1 => tsize = nums[k - 1],
                    "Td" if k >= 2 => tpos = (tpos.0 + nums[k - 2], tpos.1 + nums[k - 1]),
                    "Tj" => {
                        if let Some(s) = strs.last() {
                            texts.push(Text {
                                s: s.clone(),
                                at: apply(ctm, tpos.0, tpos.1),
                                size: tsize,
                                det: ctm[0] * ctm[3] - ctm[1] * ctm[2],
                            });
                        }
                    }
                    _ => {}
                }
                if !op.starts_with('/') {
                    nums.clear();
                    strs.clear();
                }
            }
        }
    }
    (shapes, texts)
}

/// A board with one part per side: the bottom part has a through pad (with its hole) right of its origin and a
/// rectangular surface pad left of it, so a missing mirror moves both.
fn board() -> Board {
    let mut b = Board::builder(2, mm(1.6));
    b.outline_rect(Rect::new(Point::ORIGIN, Point::mm(W, H)));
    let n = b.net("N1");
    let bot = b.add_component("U2", "X", Point::mm(10.0, 15.0), 0.0, Side::Bottom);
    b.add_th_pad(
        Some(bot),
        "1",
        Point::mm(13.0, 15.0),
        PadShape::round(mm(1.8)),
        Hole::round(mm(1.0), true),
        Some(n),
    );
    b.add_smd_pad(
        Some(bot),
        "2",
        Point::mm(8.0, 15.0),
        Layer::Copper(1),
        PadShape::rect(mm(1.0), mm(0.6)),
        Some(n),
    );
    let top = b.add_component("U1", "X", Point::mm(30.0, 15.0), 0.0, Side::Top);
    b.add_smd_pad(
        Some(top),
        "1",
        Point::mm(33.0, 15.0),
        Layer::Copper(0),
        PadShape::rect(mm(1.0), mm(0.6)),
        Some(n),
    );
    b.build()
}

/// Page x of board x on the given side's print.
fn page_x(side: Side, x: f64) -> f64 {
    match side {
        Side::Top => MARGIN + x,
        Side::Bottom => MARGIN + W - x,
    }
}

fn find(shapes: &[Shape], at: (f64, f64), size: (f64, f64)) -> Option<&Shape> {
    shapes.iter().find(|s| {
        let (c, z) = (s.center(), s.size());
        (c.0 - at.0).abs() < 0.01
            && (c.1 - at.1).abs() < 0.01
            && (z.0 - size.0).abs() < 0.01
            && (z.1 - size.1).abs() < 0.01
    })
}

#[test]
fn the_bottom_assembly_print_mirrors_pads_with_the_layer() {
    let bd = board();
    let y = MARGIN + 15.0;
    let (shapes, _) = interpret(&assembly_page(&bd, Side::Bottom));
    let th = find(&shapes, (page_x(Side::Bottom, 13.0), y), (1.8, 1.8));
    assert!(
        th.is_some(),
        "through pad not at the mirrored place {:.3}: {shapes:?}",
        page_x(Side::Bottom, 13.0)
    );
    let smd = find(&shapes, (page_x(Side::Bottom, 8.0), y), (1.0, 0.6));
    assert!(
        smd.is_some(),
        "surface pad not at the mirrored place {:.3}: {shapes:?}",
        page_x(Side::Bottom, 8.0)
    );
    // nothing of the bottom part stays at its unmirrored place
    assert!(find(&shapes, (page_x(Side::Top, 13.0), y), (1.8, 1.8)).is_none());
    // control: the top print is not mirrored
    let (top, _) = interpret(&assembly_page(&bd, Side::Top));
    assert!(find(&top, (page_x(Side::Top, 33.0), y), (1.0, 0.6)).is_some());
}

#[test]
fn designators_follow_the_mirror_but_stay_readable() {
    let bd = board();
    for (side, des, x) in [(Side::Bottom, "U2", 10.0), (Side::Top, "U1", 30.0)] {
        let (_, texts) = interpret(&assembly_page(&bd, side));
        let t = texts
            .iter()
            .find(|t| t.s == des)
            .unwrap_or_else(|| panic!("{des} not printed: {texts:?}"));
        assert!(t.det > 0.0, "{des} printed mirrored: {t:?}");
        let centre = t.at.0 + text_width(des, t.size) / 2.0;
        assert!(
            (centre - page_x(side, x)).abs() < 0.01,
            "{des} centred at {centre:.3}, its part at {:.3}",
            page_x(side, x)
        );
    }
}
