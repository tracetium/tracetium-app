//! Stroke font for board text in the 3D view.
//!
//! The glyph table below is a verbatim copy of the lane-local font of the LOUT
//! lane (`lanes/lout/tr-out/src/font.rs`, same project, MIT OR Apache-2.0, own
//! glyph design – no font data from any other project) so that silkscreen in
//! the 3D view matches the 2D outputs. It is replaced by the shared tr-render /
//! tr-out font module once that exists (R4, model request 8).
//!
//! Metric convention (same as the LOUT lane): grid cap height 8 units, advance 6
//! units; for a text of height `h` and stroke `w` the unit is `u = (h − w) / 8`,
//! glyph `i` starts at `x = i · (6u + w) + w/2`, centre lines from `w/2` above
//! the anchor; anchor = bottom-left of the text box; `mirrored` reflects in local
//! X, then the text turns by `rotation` (CCW, degrees) about the anchor; `\n`
//! starts a new line `12u + w` lower. Characters without a glyph draw as `?`.

use std::sync::OnceLock;

/// Cap height in grid units.
pub const CAP: f64 = 8.0;
/// Advance in grid units (without the stroke width).
pub const ADVANCE: f64 = 6.0;
/// Line pitch in grid units (without the stroke width).
pub const LINE: f64 = 12.0;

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
fn glyph(c: char) -> Option<&'static Glyph> {
    let t = table();
    t.binary_search_by_key(&c, |(k, _)| *k)
        .ok()
        .map(|i| &t[i].1)
}

/// Laid-out text: centre-line polylines in mm (each ≥ 2 points; a dot is a
/// zero-length segment).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Laid {
    pub strokes: Vec<Vec<[f64; 2]>>,
    /// Characters drawn as `?` (no glyph).
    pub missing: usize,
}

/// Lay out `text` at `anchor` (mm) with cap height `height` and stroke `stroke`
/// (mm), see the module doc for the metric convention.
pub fn layout(
    text: &str,
    anchor: [f64; 2],
    height: f64,
    stroke: f64,
    rotation: f64,
    mirrored: bool,
) -> Laid {
    let mut out = Laid::default();
    if height <= 0.0 {
        return out;
    }
    let u = (height - stroke).max(0.0) / CAP;
    let half = stroke / 2.0;
    let (s, c) = rotation.to_radians().sin_cos();
    let sx = if mirrored { -1.0 } else { 1.0 };
    let place = |lx: f64, ly: f64| {
        let x = sx * lx;
        [anchor[0] + x * c - ly * s, anchor[1] + x * s + ly * c]
    };
    let qmark = glyph('?').expect("? glyph");
    for (li, line) in text.split('\n').enumerate() {
        let y0 = half - li as f64 * (LINE * u + stroke);
        for (i, ch) in line.chars().filter(|c| *c != '\r').enumerate() {
            let g = match glyph(ch) {
                Some(g) => g,
                None if ch.is_whitespace() => continue,
                None => {
                    out.missing += 1;
                    qmark
                }
            };
            let x0 = i as f64 * (ADVANCE * u + stroke) + half;
            for poly in g {
                let mut v: Vec<[f64; 2]> = poly
                    .iter()
                    .map(|&(gx, gy)| place(x0 + gx * u, y0 + gy * u))
                    .collect();
                if v.len() == 1 {
                    v.push(v[0]);
                }
                out.strokes.push(v);
            }
        }
    }
    out
}

/// The string a board text shows: `.Designator` / `.Comment` (and texts with
/// that role) resolve from the owning component.
pub fn resolve(board: &tr_model::Board, t: &tr_model::Text) -> String {
    use tr_model::TextRole;
    if let Some(comp) = t.component.and_then(|id| board.component(id)) {
        let key = t.text.trim().to_ascii_lowercase();
        if t.role == TextRole::Designator || key == ".designator" {
            return comp.designator.clone();
        }
        if t.role == TextRole::Comment || key == ".comment" {
            return comp.comment.clone();
        }
    }
    t.text.clone()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn metrics() {
        // capital ink spans 0 … h above the anchor, 'H' starts at w/2
        let l = layout("HI", [10.0, 5.0], 1.0, 0.2, 0.0, false);
        assert_eq!(l.missing, 0);
        let ys: Vec<f64> = l.strokes.iter().flatten().map(|p| p[1]).collect();
        let (lo, hi) = (
            ys.iter().cloned().fold(f64::MAX, f64::min),
            ys.iter().cloned().fold(f64::MIN, f64::max),
        );
        assert!(
            (lo - 5.1).abs() < 1e-12 && (hi - 5.9).abs() < 1e-12,
            "{lo} {hi}"
        );
        let xs: Vec<f64> = l.strokes.iter().flatten().map(|p| p[0]).collect();
        assert!((xs.iter().cloned().fold(f64::MAX, f64::min) - 10.1).abs() < 1e-12);
        // rotation 90° about the anchor, mirrored runs to the left
        let r = layout("H", [0.0, 0.0], 1.0, 0.2, 90.0, false);
        assert!(r
            .strokes
            .iter()
            .flatten()
            .all(|p| p[0] <= 1e-12 && p[1] >= -1e-12));
        let m = layout("H", [0.0, 0.0], 1.0, 0.2, 0.0, true);
        assert!(m.strokes.iter().flatten().all(|p| p[0] <= 1e-12));
        // unknown glyph → '?'
        assert_eq!(
            layout("a\u{2603}", [0.0, 0.0], 1.0, 0.1, 0.0, false).missing,
            1
        );
        assert!(table().len() >= 90);
    }
}
