//! Power port symbols (QUEUE Q-056, P-schematic-0060): the 11 styles of the reference's Power Port › Style list.
//!
//! Stored `Style` ordinals 0…6 follow the scripting API's `TPowerObjectStyle` order (Circle, Arrow, Bar, Wave, Power
//! Ground, Signal Ground, Earth – reference notes); the corpus holds 2, 4 and 6 (Bar, Power Ground, Earth) and a
//! record without `Style` is 0. The GOST ordinals 7…10 are UNVERIFIED (no sample file holds them yet).
//! Proportions of the glyphs are UNVERIFIED against the reference drawings (no oracle lane, QUEUE Q-030): the
//! stem is 100 mil long (the old single glyph), symbols stay within ±50 mil of the axis.
//!
//! Glyph coordinates are in mil, `u` along the port's direction from its hot spot, `v` to the left of it.

/// (stored ordinal, name in the Style list) in the reference's list order (alphabetical).
pub const STYLES: [(i32, &str); 11] = [
    (1, "Arrow"),
    (2, "Bar"),
    (0, "Circle"),
    (6, "Earth"),
    (7, "GOST Arrow"),
    (10, "GOST Bar"),
    (9, "GOST Earth"),
    (8, "GOST Power Ground"),
    (4, "Power Ground"),
    (5, "Signal Ground"),
    (3, "Wave"),
];

/// Bar, the style of the VCC preset (Wiring toolbar VCC button).
pub const STYLE_BAR: i32 = 2;
/// Power Ground, the style of the GND preset (Wiring toolbar GND button).
pub const STYLE_POWER_GROUND: i32 = 4;

/// The name of a stored style ordinal (`None` for an unknown ordinal, e.g. Custom from imports).
pub fn style_name(style: i32) -> Option<&'static str> {
    STYLES.iter().find(|(s, _)| *s == style).map(|(_, n)| *n)
}

/// One stroke of a glyph: points (u, v) in mil, closed, filled.
#[derive(Debug, Clone, PartialEq)]
pub struct Stroke {
    pub pts: Vec<(f64, f64)>,
    pub closed: bool,
    pub filled: bool,
}

/// A power port symbol: its strokes.
#[derive(Debug, Clone, PartialEq)]
pub struct Glyph {
    pub strokes: Vec<Stroke>,
}

/// Where the name of a power port stands and how it hangs there: the point (u, 0) in mil and its justification. The
/// name is always horizontal and centred on the axis of the port; its text box starts at `u` (measured with fonts 10
/// and 20), 20 mil further for a port that points right or left. An unknown ordinal is drawn as Bar.
pub fn name_place(style: i32, orientation: u8) -> ((f64, f64), u8) {
    let u = match style {
        4..=6 | 10 => 200.0,
        8 => 240.0,
        9 => 280.0,
        _ => 100.0,
    };
    let (beside, just) = match orientation & 3 {
        0 => (20.0, 3),
        1 => (0.0, 1),
        2 => (20.0, 5),
        _ => (0.0, 7),
    };
    ((u + beside, 0.0), just)
}

fn line(pts: &[(f64, f64)]) -> Stroke {
    Stroke {
        pts: pts.to_vec(),
        closed: false,
        filled: false,
    }
}

fn shape(pts: &[(f64, f64)], filled: bool) -> Stroke {
    Stroke {
        pts: pts.to_vec(),
        closed: true,
        filled,
    }
}

fn bar(u: f64, half: f64) -> Stroke {
    line(&[(u, -half), (u, half)])
}

/// The glyph of a stored style; an unknown ordinal draws as Bar.
pub fn glyph(style: i32) -> Glyph {
    let stem = |len: f64| line(&[(0.0, 0.0), (len, 0.0)]);
    let strokes = match style {
        // Circle: short stem, open circle on the end
        0 => {
            let (c, r) = (80.0, 20.0);
            let ring: Vec<(f64, f64)> = (0..24)
                .map(|k| {
                    let t = k as f64 / 24.0 * std::f64::consts::TAU;
                    (c + r * t.cos(), r * t.sin())
                })
                .collect();
            vec![stem(c - r), shape(&ring, false)]
        }
        // Arrow: stem, open triangle pointing away from the hot spot
        1 => vec![
            stem(70.0),
            shape(&[(70.0, -25.0), (100.0, 0.0), (70.0, 25.0)], false),
        ],
        // Wave: stem, one sine period across the end
        3 => {
            let wave: Vec<(f64, f64)> = (0..=16)
                .map(|k| {
                    let t = k as f64 / 16.0;
                    (
                        90.0 + 10.0 * (t * std::f64::consts::TAU).sin(),
                        -40.0 + 80.0 * t,
                    )
                })
                .collect();
            vec![stem(90.0), line(&wave)]
        }
        // Power Ground: stem, three bars getting shorter
        4 => vec![
            stem(100.0),
            bar(100.0, 50.0),
            bar(120.0, 32.0),
            bar(140.0, 14.0),
        ],
        // Signal Ground: stem, open triangle pointing away
        5 => vec![
            stem(100.0),
            shape(&[(100.0, -50.0), (100.0, 50.0), (140.0, 0.0)], false),
        ],
        // Earth: stem, bar, three slanted strokes below it
        6 => {
            let mut s = vec![stem(100.0), bar(100.0, 50.0)];
            for v in [50.0, 10.0, -30.0] {
                s.push(line(&[(100.0, v), (130.0, v - 20.0)]));
            }
            s
        }
        // GOST Arrow: stem with an open arrow head (two strokes) at the end
        7 => vec![
            stem(100.0),
            line(&[(75.0, -15.0), (100.0, 0.0), (75.0, 15.0)]),
        ],
        // GOST Power Ground: stem, three bars of equal spacing, the first one the widest
        8 => vec![
            stem(100.0),
            bar(100.0, 50.0),
            bar(115.0, 30.0),
            bar(130.0, 10.0),
        ],
        // GOST Earth: stem, bar, short hatching strokes under it
        9 => {
            let mut s = vec![stem(100.0), bar(100.0, 50.0)];
            for k in 0..5 {
                let v = 50.0 - 20.0 * k as f64;
                s.push(line(&[(100.0, v), (115.0, v - 15.0)]));
            }
            s
        }
        // GOST Bar: stem, bar, filled square marker in the middle of the bar
        10 => vec![
            stem(100.0),
            bar(100.0, 50.0),
            shape(
                &[(92.0, -8.0), (100.0, -8.0), (100.0, 8.0), (92.0, 8.0)],
                true,
            ),
        ],
        // Bar (2) and anything unknown: stem, bar across the end
        _ => vec![stem(100.0), bar(100.0, 50.0)],
    };
    Glyph { strokes }
}

/// Glyph point (u, v) in mil → world offset from the hot spot for a port of `orientation` (0 = right, 1 = up, 2 =
/// left, 3 = down; RefEDA's 90° steps), in internal units.
pub fn to_world(orientation: u8, (u, v): (f64, f64)) -> (i64, i64) {
    let m = tr_model::units::mil(1.0) as f64;
    let (dx, dy) = match orientation & 3 {
        0 => (1.0, 0.0),
        1 => (0.0, 1.0),
        2 => (-1.0, 0.0),
        _ => (0.0, -1.0),
    };
    // v = left of the direction: (−dy, dx)
    let x = (u * dx - v * dy) * m;
    let y = (u * dy + v * dx) * m;
    (x.round() as i64, y.round() as i64)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_eleven_styles_have_names_and_distinct_glyphs() {
        assert_eq!(STYLES.len(), 11);
        let mut seen: Vec<Glyph> = vec![];
        for (s, n) in STYLES {
            assert_eq!(style_name(s), Some(n));
            let g = glyph(s);
            assert!(!g.strokes.is_empty(), "{n}");
            // the stem starts at the hot spot
            assert_eq!(g.strokes[0].pts[0], (0.0, 0.0), "{n}");
            // within ±50 mil of the axis, beyond the hot spot
            for st in &g.strokes {
                for &(u, v) in &st.pts {
                    assert!(
                        (0.0..=150.0).contains(&u) && v.abs() <= 50.0,
                        "{n}: {u}, {v}"
                    );
                }
            }
            assert!(!seen.contains(&g), "{n} draws like another style");
            seen.push(g);
        }
        assert_eq!(style_name(11), None);
        assert_eq!(glyph(42), glyph(STYLE_BAR));
        assert_eq!(style_name(STYLE_BAR), Some("Bar"));
        assert_eq!(style_name(STYLE_POWER_GROUND), Some("Power Ground"));
        assert_eq!(style_name(0), Some("Circle"));
    }

    #[test]
    fn orientation_turns_the_glyph_in_90_degree_steps() {
        let m = tr_model::units::mil(1.0);
        assert_eq!(to_world(0, (100.0, 50.0)), (100 * m, 50 * m));
        assert_eq!(to_world(1, (100.0, 50.0)), (-50 * m, 100 * m));
        assert_eq!(to_world(2, (100.0, 50.0)), (-100 * m, -50 * m));
        assert_eq!(to_world(3, (100.0, 50.0)), (50 * m, -100 * m));
    }
}
