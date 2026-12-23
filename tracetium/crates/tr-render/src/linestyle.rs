//! Dashed / dotted / dash-dot sheet lines and polylines (QUEUE Q-228 phase 1).
//!
//! Two looks, both measured in RefEDA on one scratch sheet (16 lines 1600 mil long, style × width, and 4 polylines
//! with two 45° legs; screen captures at two zoom levels and the vector export):
//!
//! * **Screen** ([`screen_marks`]): the pattern is a multiple of the pen width `p` on screen (at least one pixel) –
//!   dashed 3p on / p off, dotted p / p, dash-dot 3p / p / p / p – with flat ends. The Smallest width is a
//!   one-pixel pen at every zoom level, so its pattern does not grow with the zoom. That the pattern runs on over
//!   the vertices of a polyline is UNVERIFIED (no capture was analysed for it).
//! * **Vector output** ([`output_marks`]): every leg carries a whole number of periods – `n = floor(L / nominal)`,
//!   period `L / n` – with the nominal period 5w (dashed), 2w (dotted) and 7w (dash-dot) of the width class
//!   (Smallest counts as Small: w = 10 mil). A dashed period is a dash of 5/8 and a gap of 3/8; a dotted period one
//!   dot at its start; a dash-dot period a dash of 1/2 and a dot at 3/4. Dashes have round ends, a dot is a disc of
//!   the stroke width. These fractions and nominals reproduce every measured row within 0.3 mil (1600 mil lines:
//!   32 / 10 / 6 dashes, 80 / 26 / 16 dots, 22 / 7 / 4 dash-dots for Small / Medium / Large; 1131 mil legs: 22
//!   dashes, 16 dash-dots). A leg shorter than one nominal period gets one period (UNVERIFIED – not measured).
use egui::{Pos2, Rect};
use tr_model::sch::LineStyle;

/// One drawn piece of a styled line, in screen points.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Mark {
    /// A stroked piece from `.0` to `.1`.
    Dash(Pos2, Pos2),
    /// A disc of the stroke width.
    Dot(Pos2),
}

/// The part `[a, b]` (distances from `p0`) of the segment `p0 → p1` inside `clip`, if any (Liang–Barsky).
fn inside(p0: Pos2, p1: Pos2, clip: Rect) -> Option<(f32, f32)> {
    let d = p1 - p0;
    let len = d.length();
    if len <= 0.0 {
        return None;
    }
    let (mut t0, mut t1) = (0.0f32, 1.0f32);
    for (delta, lo, hi) in [
        (d.x, clip.min.x - p0.x, clip.max.x - p0.x),
        (d.y, clip.min.y - p0.y, clip.max.y - p0.y),
    ] {
        if delta == 0.0 {
            if lo > 0.0 || hi < 0.0 {
                return None;
            }
        } else {
            let (a, b) = (lo / delta, hi / delta);
            t0 = t0.max(a.min(b));
            t1 = t1.min(a.max(b));
        }
    }
    (t0 <= t1).then_some((t0 * len, t1 * len))
}

/// Legs of a path with a length: (start, unit direction, length).
fn legs(pts: &[Pos2]) -> impl Iterator<Item = (Pos2, egui::Vec2, f32)> + '_ {
    pts.windows(2).filter_map(|w| {
        let d = w[1] - w[0];
        let len = d.length();
        (len > 0.0 && len.is_finite()).then(|| (w[0], d / len, len))
    })
}

/// The marks of a non-solid line on screen: `pen` = the stroke width in screen points. Only marks that touch `clip`
/// are returned. A solid style returns nothing (the caller draws the plain line).
pub fn screen_marks(pts: &[Pos2], style: LineStyle, pen: f32, clip: Rect) -> Vec<Mark> {
    let p = pen.max(1.0);
    // (start, length) of the "on" pieces of one period, and the period
    let (on, period): (&[(f32, f32)], f32) = match style {
        LineStyle::Solid => return Vec::new(),
        LineStyle::Dashed => (&[(0.0, 3.0)], 4.0),
        LineStyle::Dotted => (&[(0.0, 1.0)], 2.0),
        LineStyle::DashDot => (&[(0.0, 3.0), (4.0, 1.0)], 6.0),
    };
    let period = period * p;
    let clip = clip.expand(p);
    let mut out = Vec::new();
    let mut travelled = 0.0f64;
    for (start, dir, len) in legs(pts) {
        if let Some((a, b)) = inside(start, start + dir * len, clip) {
            // the pattern runs on from the start of the path: distances on this leg are `travelled + local`
            let first = ((travelled + a as f64) / period as f64).floor() as i64;
            let last = ((travelled + b as f64) / period as f64).floor() as i64;
            for k in first..=last {
                let base = k as f64 * period as f64 - travelled;
                for (s, l) in on {
                    let from = (base + (*s * p) as f64).max(a as f64).max(0.0);
                    let to = (base + ((*s + *l) * p) as f64)
                        .min(b as f64)
                        .min(len as f64);
                    // (not the sliver a rounding error leaves at the end of a leg)
                    if to > from + 1e-3 {
                        out.push(Mark::Dash(
                            start + dir * from as f32,
                            start + dir * to as f32,
                        ));
                    }
                }
            }
        }
        travelled += len as f64;
    }
    out
}

/// The marks of a non-solid line in a vector output: `w` = the nominal width of the line's width class in screen
/// points (Smallest: that of Small). Only marks that touch `clip` are returned. A solid style returns nothing.
pub fn output_marks(pts: &[Pos2], style: LineStyle, w: f32, clip: Rect) -> Vec<Mark> {
    let nominal = match style {
        LineStyle::Solid => return Vec::new(),
        LineStyle::Dashed => 5.0,
        LineStyle::Dotted => 2.0,
        LineStyle::DashDot => 7.0,
    } * w;
    if nominal <= 0.0 || !nominal.is_finite() {
        return Vec::new();
    }
    let clip = clip.expand(w);
    let mut out = Vec::new();
    for (start, dir, len) in legs(pts) {
        let Some((a, b)) = inside(start, start + dir * len, clip) else {
            continue;
        };
        // (a line of exactly n periods must not lose one to rounding)
        let n = (((len / nominal) as f64 + 1e-3).floor() as i64).max(1);
        let period = len as f64 / n as f64;
        let first = ((a as f64 / period).floor() as i64).max(0);
        let last = ((b as f64 / period).floor() as i64).min(n - 1);
        let at = |d: f64| start + dir * d as f32;
        for k in first..=last {
            let base = k as f64 * period;
            match style {
                LineStyle::Dashed => out.push(Mark::Dash(at(base), at(base + period * 0.625))),
                LineStyle::Dotted => out.push(Mark::Dot(at(base))),
                LineStyle::DashDot => {
                    out.push(Mark::Dash(at(base), at(base + period * 0.5)));
                    out.push(Mark::Dot(at(base + period * 0.755)));
                }
                LineStyle::Solid => {}
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: Rect = Rect::from_min_max(Pos2::new(-1e6, -1e6), Pos2::new(1e6, 1e6));

    fn dashes(m: &[Mark]) -> Vec<(f32, f32)> {
        m.iter()
            .filter_map(|x| match x {
                Mark::Dash(a, b) => Some((a.x, b.x)),
                Mark::Dot(_) => None,
            })
            .collect()
    }
    fn dots(m: &[Mark]) -> Vec<f32> {
        m.iter()
            .filter_map(|x| match x {
                Mark::Dot(c) => Some(c.x),
                Mark::Dash(..) => None,
            })
            .collect()
    }
    fn near(a: f32, b: f32, tol: f32) -> bool {
        (a - b).abs() <= tol
    }
    /// A horizontal line of `len` from the origin (1 screen point = 1 mil in these tests).
    fn line(len: f32) -> [Pos2; 2] {
        [Pos2::ZERO, Pos2::new(len, 0.0)]
    }

    /// Vector export, 1600 mil lines: the measured number of marks and their lengths (mil) per style and width.
    #[test]
    fn output_patterns_match_the_measured_rows() {
        // dashed: (nominal width, dashes, dash, gap)
        for (w, n, dash, gap) in [
            (10.0, 32, 31.2, 18.7),
            (30.0, 10, 100.0, 60.0),
            (50.0, 6, 166.6, 100.0),
        ] {
            let m = output_marks(&line(1600.0), LineStyle::Dashed, w, ALL);
            let d = dashes(&m);
            assert_eq!(d.len(), n, "dashed w {w}");
            assert!(dots(&m).is_empty());
            assert!(
                near(d[0].0, 0.0, 0.01),
                "the pattern starts at the line start"
            );
            assert!(
                near(d[0].1 - d[0].0, dash, 0.3),
                "dashed w {w}: dash {:?}",
                d[0]
            );
            assert!(near(d[1].0 - d[0].1, gap, 0.3), "dashed w {w}: gap");
        }
        // dotted: (nominal width, dots, spacing)
        for (w, n, step) in [(10.0, 80, 20.0), (30.0, 26, 61.5), (50.0, 16, 100.0)] {
            let m = output_marks(&line(1600.0), LineStyle::Dotted, w, ALL);
            let d = dots(&m);
            assert_eq!(d.len(), n, "dotted w {w}");
            assert!(dashes(&m).is_empty());
            assert!(near(d[0], 0.0, 0.01));
            assert!(
                near(d[1] - d[0], step, 0.6),
                "dotted w {w}: {}",
                d[1] - d[0]
            );
            // no dot on the far end
            assert!(d[n - 1] < 1600.0 - step * 0.9);
        }
        // dash-dot: (nominal width, periods, dash, dash end → dot, dot → next dash); the measured dot is a piece of
        // 1 % of the period with round ends – its middle is compared
        for (w, n, dash, to_dot, to_next) in [
            (10.0, 22, 36.3, 18.1 + 0.35, 17.5 + 0.35),
            (30.0, 7, 114.2, 57.2 + 1.15, 54.9 + 1.15),
            (50.0, 4, 200.0, 100.0 + 2.1, 96.0 + 2.1),
        ] {
            let m = output_marks(&line(1600.0), LineStyle::DashDot, w, ALL);
            let (d, o) = (dashes(&m), dots(&m));
            assert_eq!((d.len(), o.len()), (n, n), "dash-dot w {w}");
            assert!(near(d[0].1 - d[0].0, dash, 0.3), "dash-dot w {w}: dash");
            assert!(near(o[0] - d[0].1, to_dot, 0.3), "dash-dot w {w}: dot");
            assert!(near(d[1].0 - o[0], to_next, 0.3), "dash-dot w {w}: next");
        }
    }

    /// Vector export, the polylines: each 45° leg (800 mil in x and y) carries a whole number of periods – 22 dashes
    /// of 32.1 mil, 16 dash-dots with a dash of 35.3 mil – and the second leg starts with a dash on the vertex.
    #[test]
    fn output_pattern_is_fitted_to_every_leg() {
        let poly = [
            Pos2::new(0.0, 0.0),
            Pos2::new(800.0, 800.0),
            Pos2::new(1600.0, 0.0),
        ];
        let len = |m: &Mark| match m {
            Mark::Dash(a, b) => (*b - *a).length(),
            Mark::Dot(_) => 0.0,
        };
        let m = output_marks(&poly, LineStyle::Dashed, 10.0, ALL);
        assert_eq!(m.len(), 44);
        assert!(m.iter().all(|x| near(len(x), 32.1, 0.3)));
        assert!(matches!(m[22], Mark::Dash(a, _) if a == Pos2::new(800.0, 800.0)));
        let m = output_marks(&poly, LineStyle::DashDot, 10.0, ALL);
        let d: Vec<_> = m.iter().filter(|x| matches!(x, Mark::Dash(..))).collect();
        assert_eq!((m.len(), d.len()), (64, 32));
        assert!(d.iter().all(|x| near(len(x), 35.3, 0.3)));
        // a leg shorter than one nominal period still shows its style: one period
        assert_eq!(
            output_marks(&line(30.0), LineStyle::Dashed, 10.0, ALL).len(),
            1
        );
    }

    /// Screen: runs measured in the captures – a 4 px pen draws dashes 12 on / 4 off, dots 4 / 4, dash-dot
    /// 12 / 4 / 4 / 4; a 7 px pen 21 / 7 and 7 / 7; the one-pixel pen of the Smallest width 3 / 1.
    #[test]
    fn screen_patterns_are_multiples_of_the_pen_width() {
        let runs = |style, pen: f32| {
            let d = dashes(&screen_marks(&line(240.0), style, pen, ALL));
            (d[0].1 - d[0].0, d[1].0 - d[0].1, d[1].1 - d[1].0, d.len())
        };
        assert_eq!(runs(LineStyle::Dashed, 4.0), (12.0, 4.0, 12.0, 15));
        assert_eq!(runs(LineStyle::Dotted, 4.0), (4.0, 4.0, 4.0, 30));
        assert_eq!(runs(LineStyle::DashDot, 4.0), (12.0, 4.0, 4.0, 20));
        assert_eq!(runs(LineStyle::Dashed, 7.0).0, 21.0);
        assert_eq!(runs(LineStyle::Dotted, 7.0), (7.0, 7.0, 7.0, 18));
        // a pen thinner than one pixel is one pixel
        assert_eq!(runs(LineStyle::Dashed, 0.2), (3.0, 1.0, 3.0, 60));
        assert!(screen_marks(&line(240.0), LineStyle::Solid, 4.0, ALL).is_empty());
        assert!(output_marks(&line(240.0), LineStyle::Solid, 4.0, ALL).is_empty());
    }

    /// Only what touches the visible rectangle is produced, and it is the same pattern (no shift at the clip edge).
    #[test]
    fn marks_outside_the_view_are_not_produced() {
        let far = line(1_000_000.0);
        let clip = Rect::from_min_max(Pos2::new(5000.0, -10.0), Pos2::new(5100.0, 10.0));
        let whole = dashes(&screen_marks(&line(6000.0), LineStyle::Dashed, 4.0, ALL));
        let seen = dashes(&screen_marks(&far, LineStyle::Dashed, 4.0, clip));
        assert!(seen.len() <= 9, "{}", seen.len());
        // a dash wholly inside the clip is a dash of the unclipped line
        let inner: Vec<_> = seen
            .iter()
            .filter(|d| d.0 > 5001.0 && d.1 < 5099.0)
            .collect();
        assert!(inner.len() >= 5);
        assert!(inner.iter().all(|d| whole.contains(d)));
        let out = output_marks(&far, LineStyle::Dotted, 10.0, clip);
        assert!(out.len() <= 8 && out.len() >= 5, "{}", out.len());
        // a line that misses the view draws nothing
        let miss = [Pos2::new(0.0, 500.0), Pos2::new(9000.0, 500.0)];
        assert!(screen_marks(&miss, LineStyle::Dashed, 4.0, clip).is_empty());
        assert!(output_marks(&miss, LineStyle::Dashed, 10.0, clip).is_empty());
    }
}
