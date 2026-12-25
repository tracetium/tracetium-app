//! Board geometry as SVG path data in millimetres, Y up like the board (the page turns it over when it draws).
//!
//! Every dark shape runs counter-clockwise and every hole in it clockwise, so shapes of one path that overlap add up
//! under the non-zero rule instead of cutting each other out.

use std::collections::BTreeMap;
use std::fmt::Write as _;

use tr_out::geom::Pt;
use tr_out::gerber::{ApShape, LayerImage, Prim, RVert};
use tr_out::odbpp::{reverse_rverts, signed_area2};

type P = (f64, f64);

fn mm(v: i64) -> f64 {
    v as f64 / 1e6
}

fn xy(p: Pt) -> P {
    (mm(p.x), mm(p.y))
}

/// A number with at most four places (0.1 µm), without zeros at the end.
fn num(out: &mut String, v: f64) {
    let v = if v.is_finite() { v } else { 0.0 };
    let s = format!("{v:.4}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    out.push_str(if s == "-0" { "0" } else { s });
}

fn point(out: &mut String, cmd: char, p: P) {
    out.push(cmd);
    num(out, p.0);
    out.push(' ');
    num(out, p.1);
}

/// Arc around `c` from the current point `a` to `b`; the same start and end is a full circle.
fn arc(out: &mut String, a: P, b: P, c: P, ccw: bool) {
    let r = (a.0 - c.0).hypot(a.1 - c.1);
    let half = |out: &mut String, end: P, large: bool| {
        out.push('A');
        num(out, r);
        out.push(' ');
        num(out, r);
        let _ = write!(out, " 0 {} {}", u8::from(large), u8::from(ccw));
        point(out, ' ', end);
    };
    if a == b {
        half(out, (2.0 * c.0 - a.0, 2.0 * c.1 - a.1), false);
        half(out, b, false);
        return;
    }
    let angle = |p: P| (p.1 - c.1).atan2(p.0 - c.0);
    let turn = if ccw {
        angle(b) - angle(a)
    } else {
        angle(a) - angle(b)
    };
    let large = turn.rem_euclid(std::f64::consts::TAU) > std::f64::consts::PI;
    half(out, b, large);
}

fn circle(out: &mut String, c: P, r: f64, ccw: bool) {
    let a = (c.0 + r, c.1);
    point(out, 'M', a);
    arc(out, a, a, c, ccw);
    out.push('Z');
}

fn polygon(out: &mut String, pts: &[P], ccw: bool) {
    let area: f64 = (0..pts.len())
        .map(|i| {
            let (a, b) = (pts[i], pts[(i + 1) % pts.len()]);
            a.0 * b.1 - b.0 * a.1
        })
        .sum();
    let turned = (area > 0.0) != ccw;
    for i in 0..pts.len() {
        let p = pts[if turned { pts.len() - 1 - i } else { i }];
        point(out, if i == 0 { 'M' } else { 'L' }, p);
    }
    if !pts.is_empty() {
        out.push('Z');
    }
}

/// A closed contour with arcs.
pub(crate) fn contour(out: &mut String, v: &[RVert], ccw: bool) {
    let turned;
    let v = if (signed_area2(v) > 0.0) == ccw {
        v
    } else {
        turned = reverse_rverts(v);
        &turned
    };
    let Some(first) = v.first() else { return };
    point(out, 'M', xy(first.p));
    for (i, a) in v.iter().enumerate() {
        let b = xy(v[(i + 1) % v.len()].p);
        match a.arc {
            Some((c, ccw)) => arc(out, xy(a.p), b, xy(c), ccw),
            None => point(out, 'L', b),
        }
    }
    out.push('Z');
}

/// A round-ended bar from `a` to `b` (a slot, an obround pad).
pub(crate) fn bar(out: &mut String, a: P, b: P, width: f64) {
    let r = width / 2.0;
    let len = (b.0 - a.0).hypot(b.1 - a.1);
    if len <= 0.0 {
        circle(out, a, r, true);
        return;
    }
    // normal to the right of a → b: the outline runs counter-clockwise from there
    let n = ((b.1 - a.1) / len * r, -(b.0 - a.0) / len * r);
    let at = |p: P, s: f64| (p.0 + s * n.0, p.1 + s * n.1);
    point(out, 'M', at(a, 1.0));
    point(out, 'L', at(b, 1.0));
    arc(out, at(b, 1.0), at(b, -1.0), b, true);
    point(out, 'L', at(a, -1.0));
    arc(out, at(a, -1.0), at(a, 1.0), a, true);
    out.push('Z');
}

/// The aperture `ap` of `img` flashed at `at`.
fn flash(out: &mut String, img: &LayerImage, ap: u32, at: Pt) {
    match img.apertures.list.get(ap as usize) {
        Some((ApShape::Outline(k), _)) => outline(out, &img.apertures.outlines[*k as usize], at),
        Some((shape, _)) => standard(out, *shape, at),
        None => {}
    }
}

/// An outline with its holes, given around `at`.
pub(crate) fn outline(out: &mut String, contours: &[Vec<Pt>], at: Pt) {
    for (i, c) in contours.iter().enumerate() {
        let pts: Vec<P> = c.iter().map(|q| xy(at + *q)).collect();
        polygon(out, &pts, i == 0);
    }
}

/// Smallest and largest X and Y of a closed contour with arcs, in millimetres; `None` without points.
pub(crate) fn extent(v: &[RVert]) -> Option<[f64; 4]> {
    let mut e: Option<[f64; 4]> = None;
    let mut add = |(x, y): P| {
        let e = e.get_or_insert([x, y, x, y]);
        *e = [e[0].min(x), e[1].min(y), e[2].max(x), e[3].max(y)];
    };
    for (i, a) in v.iter().enumerate() {
        add(xy(a.p));
        let Some((c, ccw)) = a.arc else { continue };
        let (a, b, c) = (xy(a.p), xy(v[(i + 1) % v.len()].p), xy(c));
        let (from, to) = if ccw { (a, b) } else { (b, a) };
        let angle = |p: P| (p.1 - c.1).atan2(p.0 - c.0);
        let after = |t: f64| (t - angle(from)).rem_euclid(std::f64::consts::TAU);
        let r = (a.0 - c.0).hypot(a.1 - c.1);
        // the rightmost, highest, leftmost and lowest point of the circle, where the arc passes them
        for (k, d) in [(1.0, 0.0), (0.0, 1.0), (-1.0, 0.0), (0.0, -1.0)]
            .into_iter()
            .enumerate()
        {
            if a == b || after(k as f64 * std::f64::consts::FRAC_PI_2) <= after(angle(to)) {
                add((c.0 + r * d.0, c.1 + r * d.1));
            }
        }
    }
    e
}

/// A standard shape at `at` ([`ApShape::Outline`] has its points elsewhere: [`outline`]).
pub(crate) fn standard(out: &mut String, shape: ApShape, at: Pt) {
    let o = xy(at);
    let turned = |x: f64, y: f64, mdeg: i32| {
        let (s, c) = (f64::from(mdeg) / 1000.0).to_radians().sin_cos();
        (o.0 + x * c - y * s, o.1 + x * s + y * c)
    };
    let rect = |out: &mut String, w: i64, h: i64, rot: i32| {
        let (w, h) = (mm(w) / 2.0, mm(h) / 2.0);
        let corners = [(-w, -h), (w, -h), (w, h), (-w, h)];
        polygon(out, &corners.map(|(x, y)| turned(x, y, rot)), true);
    };
    let obround = |out: &mut String, w: i64, h: i64, rot: i32| {
        let half = mm((w - h).abs()) / 2.0;
        let (x, y) = if w >= h { (half, 0.0) } else { (0.0, half) };
        let (a, b) = (turned(-x, -y, rot), turned(x, y, rot));
        bar(out, a, b, mm(w.min(h)));
    };
    match shape {
        ApShape::Circle(d) => circle(out, o, mm(d) / 2.0, true),
        ApShape::Donut { outer, inner } => {
            circle(out, o, mm(outer) / 2.0, true);
            circle(out, o, mm(inner) / 2.0, false);
        }
        ApShape::Rect(w, h) => rect(out, w, h, 0),
        ApShape::RotRect { w, h, rot } => rect(out, w, h, rot),
        ApShape::Obround(w, h) => obround(out, w, h, 0),
        ApShape::RotObround { w, h, rot } => obround(out, w, h, rot),
        ApShape::RoundRect { w, h, r, rot } => {
            let (w, h, r) = (mm(w) / 2.0, mm(h) / 2.0, mm(r));
            // start, end and centre of each corner, counter-clockwise
            let corners = [
                ((w - r, -h), (w, r - h), (w - r, r - h)),
                ((w, h - r), (w - r, h), (w - r, h - r)),
                ((r - w, h), (-w, h - r), (r - w, h - r)),
                ((-w, r - h), (r - w, -h), (r - w, r - h)),
            ];
            for (i, (a, b, c)) in corners.into_iter().enumerate() {
                let (a, b, c) = (
                    turned(a.0, a.1, rot),
                    turned(b.0, b.1, rot),
                    turned(c.0, c.1, rot),
                );
                point(out, if i == 0 { 'M' } else { 'L' }, a);
                if r > 0.0 {
                    arc(out, a, b, c, true);
                }
            }
            out.push('Z');
        }
        ApShape::Outline(_) => {}
    }
}

/// Objects drawn one after the other in one polarity: a filled path and the lines by their width.
#[derive(Default)]
pub(crate) struct Run {
    /// `false`: the objects cut into what was drawn before.
    pub dark: bool,
    pub fill: String,
    /// Width in units of 0.1 µm → path of the centre lines.
    pub strokes: BTreeMap<i64, String>,
}

impl Run {
    fn is_empty(&self) -> bool {
        self.fill.is_empty() && self.strokes.is_empty()
    }
}

/// A layer image as runs of equal polarity, in drawing order.
pub(crate) fn runs(img: &LayerImage) -> Vec<Run> {
    let mut all = vec![Run {
        dark: true,
        ..Run::default()
    }];
    for prim in &img.prims {
        if let Prim::Polarity { dark } = prim {
            if all.last().is_some_and(|r| r.dark != *dark) {
                all.push(Run {
                    dark: *dark,
                    ..Run::default()
                });
            }
            continue;
        }
        let Some(run) = all.last_mut() else { break };
        let width = |ap: u32| match img.apertures.list.get(ap as usize).map(|a| a.0) {
            Some(ApShape::Circle(d)) => d,
            Some(ApShape::Rect(w, h) | ApShape::Obround(w, h)) => w.min(h),
            _ => 100_000,
        };
        let (fill, strokes) = (&mut run.fill, &mut run.strokes);
        match prim {
            Prim::Flash { ap, at, .. } => flash(fill, img, *ap, *at),
            Prim::Line { ap, a, b, .. } if a == b => flash(fill, img, *ap, *a),
            Prim::Line { ap, a, b, .. } => {
                let d = strokes.entry(width(*ap) / 100).or_default();
                point(d, 'M', xy(*a));
                point(d, 'L', xy(*b));
            }
            Prim::Arc {
                ap,
                start,
                end,
                center,
                ccw,
                ..
            } => {
                let d = strokes.entry(width(*ap) / 100).or_default();
                point(d, 'M', xy(*start));
                arc(d, xy(*start), xy(*end), xy(*center), *ccw);
            }
            Prim::Region { pts, .. } => contour(fill, pts, true),
            Prim::Polarity { .. } => {}
        }
    }
    all.retain(|r| !r.is_empty());
    all
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_are_short_and_never_minus_zero() {
        let n = |v| {
            let mut s = String::new();
            num(&mut s, v);
            s
        };
        assert_eq!(n(1.5), "1.5");
        assert_eq!(n(-0.00001), "0");
        assert_eq!(n(10.0), "10");
        assert_eq!(n(f64::NAN), "0");
    }

    #[test]
    fn an_arc_says_whether_it_is_the_long_way_round() {
        let d = |a, b, ccw| {
            let mut s = String::new();
            arc(&mut s, a, b, (0.0, 0.0), ccw);
            s
        };
        assert_eq!(d((1.0, 0.0), (0.0, 1.0), true), "A1 1 0 0 1 0 1");
        assert_eq!(d((1.0, 0.0), (0.0, 1.0), false), "A1 1 0 1 0 0 1");
        // a full circle is two halves: one arc back to its start draws nothing
        assert_eq!(
            d((1.0, 0.0), (1.0, 0.0), true),
            "A1 1 0 0 1 -1 0A1 1 0 0 1 1 0"
        );
    }

    #[test]
    fn an_arc_reaches_as_far_as_it_goes_and_no_further() {
        let v = |x: i64, y: i64, arc| RVert {
            p: Pt {
                x: x * 1_000_000,
                y: y * 1_000_000,
            },
            arc,
        };
        let c = Pt { x: 0, y: 0 };
        // a quarter of a circle of radius 5 through the far points of neither axis but its ends
        let quarter = [v(5, 0, Some((c, true))), v(0, 5, None)];
        assert_eq!(extent(&quarter), Some([0.0, 0.0, 5.0, 5.0]));
        let rest = [v(5, 0, Some((c, false))), v(0, 5, None)];
        assert_eq!(extent(&rest), Some([-5.0, -5.0, 5.0, 5.0]));
        let circle = [v(5, 0, Some((c, true)))];
        assert_eq!(extent(&circle), Some([-5.0, -5.0, 5.0, 5.0]));
        assert_eq!(extent(&[]), None);
    }

    #[test]
    fn polygons_get_the_direction_asked_for() {
        let square = [(0.0, 0.0), (0.0, 1.0), (1.0, 1.0), (1.0, 0.0)]; // clockwise
        let mut s = String::new();
        polygon(&mut s, &square, true);
        assert_eq!(s, "M1 0L1 1L0 1L0 0Z");
        s.clear();
        polygon(&mut s, &square, false);
        assert_eq!(s, "M0 0L0 1L1 1L1 0Z");
    }
}
