//! Lane-local **stroke font** for board text (silkscreen, copper text, drill-map legend) – a stopgap behind
//! [`layout`] until the shared tr-render / tr-out font module exists (model request #8, R4).
//!
//! Clean room: the glyphs below are our own design, drawn for this file on a small integer grid (no font data
//! from any other project). Monospaced, single-stroke centre lines; every glyph is a list of polylines.
//!
//! Grid: cap height 8 units, x-height 5, descender −3, glyph box 4 units wide, advance 6 units.
//! Metrics in board units for a text of height `h` and stroke width `w` (this is the convention the tests pin):
//! - unit `u = (h − w) / 8`; the centre lines of capitals span `w/2 … h − w/2` above the anchor, so the **ink** of a
//!   capital spans exactly `0 … h` above the anchor (descenders go below it);
//! - glyph `i` starts at `x = i · (6u + w)`; ink of a full-width glyph spans `4u + w`, gap between glyphs `2u`;
//! - the anchor is the bottom-left corner of the text box (like tr-render); `mirrored` reflects in local X (the text
//!   runs left of the anchor), then the text turns by `rotation` (CCW, degrees) about the anchor;
//! - `\n` starts a new line `12u + w` lower.
//!
//! Characters without a glyph are drawn as `?` and counted by [`layout`].

use std::sync::OnceLock;

use crate::geom::{Nm, Pt};

/// Cap height in grid units.
pub const CAP: f64 = 8.0;
/// Advance in grid units (without the stroke width).
pub const ADVANCE: f64 = 6.0;
/// Line pitch in grid units (without the stroke width).
pub const LINE: f64 = 12.0;

/// (char, polylines "x,y;x,y|x,y;…") – own design, see module doc.
const GLYPHS: &[(char, &str)] = &[
    (' ', ""),
    ('!', "2,8;2,2.5|2,0;2,0.5"),
    ('"', "1,8;1,6|3,8;3,6"),
    ('#', "1,1;1,7|3,1;3,7|0,5;4,5|0,3;4,3"),
    (
        '$',
        "4,7;3,8;1,8;0,7;0,5;1,4;3,4;4,3;4,1;3,0;1,0;0,1|2,8.75;2,-0.75",
    ),
    (
        '%',
        "0,0;4,8|0,8;0,6.5;1,6.5;1,8;0,8|3,0;3,1.5;4,1.5;4,0;3,0",
    ),
    (
        '&',
        "4,0;0.5,5.5;0.5,7;1.5,8;2.5,8;3.25,7;3.25,6;0,3;0,1;1,0;2.5,0;4,2.5",
    ),
    ('\'', "2,8;2,6"),
    ('(', "3,8.5;1.5,6.5;1.5,1.5;3,-0.5"),
    (')', "1,8.5;2.5,6.5;2.5,1.5;1,-0.5"),
    ('*', "2,7;2,3|0.3,6;3.7,4|0.3,4;3.7,6"),
    ('+', "2,1.5;2,6.5|0,4;4,4"),
    (',', "2,0.5;2,0;1,-1.5"),
    ('-', "0.5,4;3.5,4"),
    ('.', "2,0;2,0.5"),
    ('/', "0,0;4,8"),
    ('0', "1,0;0,1;0,7;1,8;3,8;4,7;4,1;3,0;1,0|0.5,1.5;3.5,6.5"),
    ('1', "0,6;2,8;2,0|0,0;4,0"),
    ('2', "0,7;1,8;3,8;4,7;4,5;0,0;4,0"),
    ('3', "0,7;1,8;3,8;4,7;4,5;3,4;1,4|3,4;4,3;4,1;3,0;1,0;0,1"),
    ('4', "3,0;3,8;0,2;4,2"),
    ('5', "4,8;0,8;0,4;3,4;4,3;4,1;3,0;1,0;0,1"),
    ('6', "4,7;3,8;1,8;0,7;0,1;1,0;3,0;4,1;4,3;3,4;0,4"),
    ('7', "0,8;4,8;1,0"),
    (
        '8',
        "1,4;0,5;0,7;1,8;3,8;4,7;4,5;3,4;1,4;0,3;0,1;1,0;3,0;4,1;4,3;3,4",
    ),
    ('9', "0,1;1,0;3,0;4,1;4,7;3,8;1,8;0,7;0,5;1,4;4,4"),
    (':', "2,5;2,4.5|2,0.5;2,0"),
    (';', "2,5;2,4.5|2,0.5;2,0;1,-1.5"),
    ('<', "4,7;0,4;4,1"),
    ('=', "0,5.5;4,5.5|0,2.5;4,2.5"),
    ('>', "0,7;4,4;0,1"),
    ('?', "0,7;1,8;3,8;4,7;4,5.5;2,4;2,2.5|2,0;2,0.5"),
    (
        '@',
        "3,2.5;2,2.5;1,3.5;1,4.5;2,5.5;3,5.5;3,2.5;4,2.5;4,7;3,8;1,8;0,7;0,1;1,0;4,0",
    ),
    ('A', "0,0;2,8;4,0|0.625,2.5;3.375,2.5"),
    ('B', "0,0;0,8;3,8;4,7;4,5;3,4;0,4|3,4;4,3;4,1;3,0;0,0"),
    ('C', "4,7;3,8;1,8;0,7;0,1;1,0;3,0;4,1"),
    ('D', "0,0;0,8;2.5,8;4,6.5;4,1.5;2.5,0;0,0"),
    ('E', "4,0;0,0;0,8;4,8|0,4;3,4"),
    ('F', "0,0;0,8;4,8|0,4;3,4"),
    ('G', "4,7;3,8;1,8;0,7;0,1;1,0;3,0;4,1;4,4;2,4"),
    ('H', "0,0;0,8|4,0;4,8|0,4;4,4"),
    ('I', "1,0;3,0|2,0;2,8|1,8;3,8"),
    ('J', "0,1;1,0;2,0;3,1;3,8|2,8;4,8"),
    ('K', "0,0;0,8|0,3;4,8|1.5,4.875;4,0"),
    ('L', "0,8;0,0;4,0"),
    ('M', "0,0;0,8;2,4;4,8;4,0"),
    ('N', "0,0;0,8;4,0;4,8"),
    ('O', "1,0;0,1;0,7;1,8;3,8;4,7;4,1;3,0;1,0"),
    ('P', "0,0;0,8;3,8;4,7;4,5;3,4;0,4"),
    ('Q', "1,0;0,1;0,7;1,8;3,8;4,7;4,1;3,0;1,0|2.5,1.5;4,0"),
    ('R', "0,0;0,8;3,8;4,7;4,5;3,4;0,4|2,4;4,0"),
    ('S', "4,7;3,8;1,8;0,7;0,5;1,4;3,4;4,3;4,1;3,0;1,0;0,1"),
    ('T', "0,8;4,8|2,8;2,0"),
    ('U', "0,8;0,1;1,0;3,0;4,1;4,8"),
    ('V', "0,8;2,0;4,8"),
    ('W', "0,8;1,0;2,5;3,0;4,8"),
    ('X', "0,0;4,8|0,8;4,0"),
    ('Y', "0,8;2,4;4,8|2,4;2,0"),
    ('Z', "0,8;4,8;0,0;4,0"),
    ('[', "3,8.5;1.5,8.5;1.5,-0.5;3,-0.5"),
    ('\\', "0,8;4,0"),
    (']', "1,8.5;2.5,8.5;2.5,-0.5;1,-0.5"),
    ('^', "0.5,6;2,8;3.5,6"),
    ('_', "0,-1;4,-1"),
    ('`', "1.5,8;2.5,6.5"),
    ('a', "4,5;4,0|4,4;3,5;1,5;0,4;0,1;1,0;3,0;4,1"),
    ('b', "0,8;0,0|0,4;1,5;3,5;4,4;4,1;3,0;1,0;0,1"),
    ('c', "4,4;3,5;1,5;0,4;0,1;1,0;3,0;4,1"),
    ('d', "4,8;4,0|4,4;3,5;1,5;0,4;0,1;1,0;3,0;4,1"),
    ('e', "0,2.5;4,2.5;4,4;3,5;1,5;0,4;0,1;1,0;3.5,0"),
    ('f', "3,8;2,8;1,7;1,0|0,5;3,5"),
    (
        'g',
        "4,5;4,-2;3,-3;1,-3;0,-2|4,4;3,5;1,5;0,4;0,1;1,0;3,0;4,1",
    ),
    ('h', "0,8;0,0|0,4;1,5;3,5;4,4;4,0"),
    ('i', "2,0;2,5|2,6.5;2,7"),
    ('j', "2,5;2,-2;1,-3;0,-3|2,6.5;2,7"),
    ('k', "0,0;0,8|0,2;4,5|1.5,3.125;4,0"),
    ('l', "1,8;2,8;2,1;3,0"),
    ('m', "0,0;0,5|0,4;1,5;2,4;2,0|2,4;3,5;4,4;4,0"),
    ('n', "0,0;0,5|0,4;1,5;3,5;4,4;4,0"),
    ('o', "1,0;0,1;0,4;1,5;3,5;4,4;4,1;3,0;1,0"),
    ('p', "0,5;0,-3|0,4;1,5;3,5;4,4;4,1;3,0;1,0;0,1"),
    ('q', "4,5;4,-3|4,4;3,5;1,5;0,4;0,1;1,0;3,0;4,1"),
    ('r', "0,0;0,5|0,3;2,5;4,5"),
    ('s', "4,4;3,5;1,5;0,4;1,2.5;3,2.5;4,1;3,0;1,0;0,1"),
    ('t', "1,8;1,1;2,0;3,0|0,5;3,5"),
    ('u', "0,5;0,1;1,0;3,0;4,1|4,5;4,0"),
    ('v', "0,5;2,0;4,5"),
    ('w', "0,5;1,0;2,3;3,0;4,5"),
    ('x', "0,0;4,5|0,5;4,0"),
    ('y', "0,5;2.125,0|4,5;1,-3;0,-3"),
    ('z', "0,5;4,5;0,0;4,0"),
    (
        '{',
        "3,8.5;2,8.5;1.5,8;1.5,4.5;1,4;1.5,3.5;1.5,0;2,-0.5;3,-0.5",
    ),
    ('|', "2,8.5;2,-0.5"),
    (
        '}',
        "1,8.5;2,8.5;2.5,8;2.5,4.5;3,4;2.5,3.5;2.5,0;2,-0.5;1,-0.5",
    ),
    ('~', "0,4;1,5;3,3;4,4"),
    // a few non-ASCII signs common on boards
    ('°', "1,8;2,8;2,7;1,7;1,8"),
    ('±', "2,2.5;2,6.5|0,4.5;4,4.5|0,1;4,1"),
    ('µ', "0,-3;0,5|0,1;1,0;3,0;4,1|4,5;4,0"),
    ('Ω', "0,0;1.5,0;0,2;0,6;1,8;3,8;4,6;4,2;2.5,0;4,0"),
];

type Glyph = Vec<Vec<(f64, f64)>>;

fn table() -> &'static Vec<(char, Glyph)> {
    static T: OnceLock<Vec<(char, Glyph)>> = OnceLock::new();
    T.get_or_init(|| {
        let mut v: Vec<(char, Glyph)> = GLYPHS
            .iter()
            .map(|(c, s)| {
                let g = s
                    .split('|')
                    .filter(|p| !p.is_empty())
                    .map(|p| {
                        p.split(';')
                            .map(|xy| {
                                let (x, y) = xy.split_once(',').expect("glyph point");
                                (x.parse().expect("glyph x"), y.parse().expect("glyph y"))
                            })
                            .collect()
                    })
                    .collect();
                (*c, g)
            })
            .collect();
        v.sort_by_key(|(c, _)| *c);
        v
    })
}

/// Glyph polylines of `c` in grid units, `None` when the font has no glyph.
pub fn glyph(c: char) -> Option<&'static Glyph> {
    let t = table();
    t.binary_search_by_key(&c, |(k, _)| *k)
        .ok()
        .map(|i| &t[i].1)
}

/// Every character with a glyph.
pub fn charset() -> impl Iterator<Item = char> {
    table().iter().map(|(c, _)| *c)
}

/// Laid-out text: polylines in absolute nm (each ≥ 2 points; a dot is a short segment).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Laid {
    pub strokes: Vec<Vec<Pt>>,
    /// Characters drawn as `?` (no glyph).
    pub missing: usize,
}

/// Unrotated, unmirrored size of the text box (width of the longest line, number of lines), in nm.
/// Width covers the ink of full-width glyphs: `n · (6u + w) − 2u`.
pub fn box_size(text: &str, height: Nm, stroke: Nm) -> (Nm, Nm) {
    let u = unit(height, stroke);
    let w = stroke as f64;
    let n = text
        .split('\n')
        .map(|l| l.chars().count())
        .max()
        .unwrap_or(0) as f64;
    let lines = text.split('\n').count().max(1) as f64;
    let width = if n == 0.0 {
        0.0
    } else {
        n * (ADVANCE * u + w) - 2.0 * u
    };
    let h = height as f64 + (lines - 1.0) * (LINE * u + w);
    (width.round() as Nm, h.round() as Nm)
}

fn unit(height: Nm, stroke: Nm) -> f64 {
    ((height - stroke).max(0)) as f64 / CAP
}

/// (cos, sin) with exact values at multiples of 90°.
pub(crate) fn cos_sin(deg: f64) -> (f64, f64) {
    let d = deg.rem_euclid(360.0);
    for (k, cs) in [
        (0.0, (1.0, 0.0)),
        (90.0, (0.0, 1.0)),
        (180.0, (-1.0, 0.0)),
        (270.0, (0.0, -1.0)),
    ] {
        if (d - k).abs() < 1e-9 {
            return cs;
        }
    }
    if (d - 360.0).abs() < 1e-9 {
        return (1.0, 0.0);
    }
    let r = d.to_radians();
    (r.cos(), r.sin())
}

/// Lay out `text` (see module doc for the metric convention).
pub fn layout(
    text: &str,
    anchor: Pt,
    height: Nm,
    stroke: Nm,
    rotation: f64,
    mirrored: bool,
) -> Laid {
    let mut out = Laid::default();
    if height <= 0 {
        return out;
    }
    let u = unit(height, stroke);
    let w = stroke as f64;
    let half = w / 2.0;
    let (c, s) = cos_sin(rotation);
    let sx = if mirrored { -1.0 } else { 1.0 };
    let place = |lx: f64, ly: f64| -> Pt {
        let x = sx * lx;
        Pt::new(
            anchor.x + (x * c - ly * s).round() as Nm,
            anchor.y + (x * s + ly * c).round() as Nm,
        )
    };
    let qmark = glyph('?').expect("? glyph");
    for (li, line) in text.split('\n').enumerate() {
        let y0 = half - li as f64 * (LINE * u + w);
        for (i, ch) in line.chars().filter(|c| *c != '\r').enumerate() {
            let g = match glyph(ch) {
                Some(g) => g,
                None if ch.is_whitespace() => continue,
                None => {
                    out.missing += 1;
                    qmark
                }
            };
            let x0 = i as f64 * (ADVANCE * u + w) + half;
            for poly in g {
                let mut v: Vec<Pt> = Vec::with_capacity(poly.len());
                for &(gx, gy) in poly {
                    let p = place(x0 + gx * u, y0 + gy * u);
                    if v.last() != Some(&p) {
                        v.push(p);
                    }
                }
                if v.len() == 1 {
                    v.push(v[0]);
                }
                out.strokes.push(v);
            }
        }
    }
    out
}

/// The string a board text shows: `.Designator` / `.Comment` (and texts with that role) resolve from the owner.
pub fn resolve(board: &tr_model::Board, t: &tr_model::Text) -> String {
    use tr_model::TextRole;
    let comp = t.component.and_then(|id| board.component(id));
    if let Some(c) = comp {
        let key = t.text.trim().to_ascii_lowercase();
        if t.role == TextRole::Designator || key == ".designator" {
            return c.designator.clone();
        }
        if t.role == TextRole::Comment || key == ".comment" {
            return c.comment.clone();
        }
    }
    t.text.clone()
}

/// Expand special strings in a board text (owner click-test #2 item 8): every `.Name` token whose name is a
/// project parameter (case-insensitive) is replaced by its value – also inside longer texts such as
/// `.UUID_A-.UUID_B` (UNVERIFIED against RefEDA output: compare with RefEDA output in the reference-tool window); a whole text `=Name` is
/// replaced the same way. Unknown names stay as written.
pub fn expand_special_strings(text: &str, params: &[(String, String)]) -> String {
    let find = |name: &str| {
        params
            .iter()
            .find(|(n, _)| n.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    };
    if let Some(name) = text.strip_prefix('=') {
        if let Some(v) = find(name.trim()) {
            return v.to_string();
        }
    }
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len());
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        let prev_word = i > 0 && (chars[i - 1].is_alphanumeric() || chars[i - 1] == '_');
        if c == '.'
            && !prev_word
            && chars
                .get(i + 1)
                .is_some_and(|n| n.is_alphabetic() || *n == '_')
        {
            let mut j = i + 1;
            while j < chars.len() && (chars[j].is_alphanumeric() || chars[j] == '_') {
                j += 1;
            }
            let name: String = chars[i + 1..j].iter().collect();
            if let Some(v) = find(&name) {
                out.push_str(v);
                i = j;
                continue;
            }
        }
        out.push(c);
        i += 1;
    }
    out
}

/// The board with project parameters expanded in its free texts, or `None` when no text changes (outputs use the
/// board as it is). Designator / comment texts keep their own resolution ([`resolve`]).
pub fn with_special_strings(
    board: &tr_model::Board,
    params: &[(String, String)],
) -> Option<tr_model::Board> {
    if params.is_empty() {
        return None;
    }
    let changes: Vec<(tr_model::TextId, String)> = board
        .texts()
        .iter()
        .filter(|t| t.role == tr_model::TextRole::Free)
        .filter_map(|t| {
            let e = expand_special_strings(&t.text, params);
            (e != t.text).then_some((t.id, e))
        })
        .collect();
    if changes.is_empty() {
        return None;
    }
    let mut b = tr_model::BoardBuilder::from_board(board.clone());
    for (id, s) in changes {
        if let Some(t) = b.text_mut(id) {
            t.text = s;
        }
    }
    Some(b.build())
}

#[cfg(test)]
mod t {
    use super::*;

    fn bbox(l: &Laid) -> (Nm, Nm, Nm, Nm) {
        let ps = l.strokes.iter().flatten();
        let (mut x0, mut y0, mut x1, mut y1) = (Nm::MAX, Nm::MAX, Nm::MIN, Nm::MIN);
        for p in ps {
            x0 = x0.min(p.x);
            y0 = y0.min(p.y);
            x1 = x1.max(p.x);
            y1 = y1.max(p.y);
        }
        (x0, y0, x1, y1)
    }

    #[test]
    fn special_strings_expand_project_parameters() {
        let p = vec![
            ("UUID_A".to_string(), "ACME".to_string()),
            ("Rev".to_string(), "B".to_string()),
        ];
        assert_eq!(expand_special_strings(".uuid_a-.Rev", &p), "ACME-B");
        assert_eq!(
            expand_special_strings("Rev..Rev 5/2026", &p),
            "Rev.B 5/2026"
        );
        assert_eq!(expand_special_strings("=Rev", &p), "B");
        assert_eq!(
            expand_special_strings(".Unknown 1.5mm", &p),
            ".Unknown 1.5mm"
        );
        assert_eq!(
            expand_special_strings("x.Rev", &p),
            "x.Rev",
            "inside a word: not a special string"
        );
    }

    #[test]
    fn printable_ascii_complete_and_in_bounds() {
        for c in (32u8..127).map(char::from) {
            let g = glyph(c).unwrap_or_else(|| panic!("no glyph for {c:?}"));
            for p in g {
                assert!(p.len() >= 2, "{c:?}");
                for &(x, y) in p {
                    assert!(
                        (0.0..=4.0).contains(&x) && (-3.0..=8.75).contains(&y),
                        "{c:?} {x},{y}"
                    );
                }
            }
        }
        assert_eq!(charset().count(), 95 + 4);
    }

    #[test]
    fn capital_ink_spans_height_exactly() {
        // h = 1 mm, w = 0.2 mm → u = 0.1 mm
        let l = layout("H", Pt::new(1000, 2000), 1_000_000, 200_000, 0.0, false);
        assert_eq!(l.strokes.len(), 3);
        // centre lines: x 0.1 … 0.5 mm, y 0.1 … 0.9 mm above the anchor → ink 0 … 0.6 / 0 … 1.0
        assert_eq!(bbox(&l), (101_000, 102_000, 501_000, 902_000));
        let (w, h) = box_size("HH", 1_000_000, 200_000);
        assert_eq!((w, h), (2 * 800_000 - 200_000, 1_000_000));
        let l2 = layout("HH", Pt::new(0, 0), 1_000_000, 200_000, 0.0, false);
        let b = bbox(&l2);
        assert_eq!(b.2 - b.0 + 200_000, w);
    }

    #[test]
    fn mirror_and_rotation() {
        let a = Pt::new(0, 0);
        let plain = layout("E", a, 1_000_000, 100_000, 0.0, false);
        let mirr = layout("E", a, 1_000_000, 100_000, 0.0, true);
        let (x0, _, x1, _) = bbox(&plain);
        let (m0, _, m1, _) = bbox(&mirr);
        assert_eq!((m0, m1), (-x1, -x0));
        let r = layout("E", a, 1_000_000, 100_000, 90.0, false);
        let (rx0, ry0, rx1, ry1) = bbox(&r);
        let (px0, py0, px1, py1) = bbox(&plain);
        assert_eq!((rx0, rx1, ry0, ry1), (-py1, -py0, px0, px1));
        let r450 = layout("E", a, 1_000_000, 100_000, 450.0, false);
        assert_eq!(r450, r);
    }

    #[test]
    fn missing_and_lines() {
        let l = layout("A\u{2603}\nB", Pt::new(0, 0), 1_000_000, 0, 0.0, false);
        assert_eq!(l.missing, 1);
        let (_, y0, _, _) = bbox(&l);
        assert_eq!(y0, -1_500_000); // B on the second line, 12u lower
        assert!(layout("x", Pt::new(0, 0), 0, 0, 0.0, false)
            .strokes
            .is_empty());
    }
}
