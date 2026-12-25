//! The chart of the size of the impedance over frequency, both axes logarithmic: the curve, its resonances, the target
//! and the frequencies above it. The pointer reads the nearest point.

use egui::{pos2, vec2, Align2, Color32, FontId, Pos2, Rect, Sense, Shape, Stroke, TextStyle, Ui};
use tr_pdn_ac::{Extremum, Sweep, ZPoint};

use super::impedance::si;
use crate::theme::palette;

const HEIGHT: f32 = 210.0;
/// Room for the labels of the axes.
const LEFT: f32 = 58.0;
const BOTTOM: f32 = 20.0;
const TOP: f32 = 6.0;
const RIGHT: f32 = 8.0;
/// Width a label of the frequency axis needs.
const LABEL: f32 = 58.0;
const RING: f32 = 3.5;
/// Width from which the target line carries its name.
const NAMED: f32 = 260.0;

/// A logarithmic axis: the decimal logarithms of its ends on the points `from` to `to`.
#[derive(Clone, Copy)]
struct Axis {
    low: f64,
    high: f64,
    from: f32,
    to: f32,
}

impl Axis {
    fn at(&self, v: f64) -> f32 {
        let t = (v.log10() - self.low) / (self.high - self.low);
        self.from + t.clamp(0.0, 1.0) as f32 * (self.to - self.from)
    }

    fn value(&self, at: f32) -> f64 {
        let t = f64::from((at - self.from) / (self.to - self.from));
        10f64.powf(self.low + t * (self.high - self.low))
    }

    /// The powers of ten on the axis.
    fn decades(&self) -> impl Iterator<Item = i32> {
        let slack = 1e-9;
        (self.low - slack).ceil() as i32..=(self.high + slack).floor() as i32
    }

    /// The lines between the powers of ten.
    fn minor(&self) -> Vec<f64> {
        let decades = self.low.floor() as i32..=self.high.floor() as i32;
        let all = decades.flat_map(|e| (2..10).map(move |k| f64::from(k) * 10f64.powi(e)));
        all.filter(|v| (self.low..=self.high).contains(&v.log10()))
            .collect()
    }
}

/// Lowest and highest |Z| of the axis: whole decades around the curve and the target.
fn span<'a>(points: impl Iterator<Item = &'a ZPoint>, target: Option<f64>) -> Option<(f64, f64)> {
    let sizes = points.map(|p| p.z.norm()).chain(target);
    let usable = sizes.filter(|z| z.is_finite() && *z > 0.0);
    let (low, high) = usable.fold((f64::INFINITY, 0.0_f64), |(l, h), z| (l.min(z), h.max(z)));
    if high == 0.0 {
        return None;
    }
    let (low, mut top) = (low.log10().floor(), high.log10().ceil());
    if top <= low {
        top = low + 1.0;
    }
    Some((low, top))
}

/// The point nearest to a frequency.
fn nearest(points: &[ZPoint], f_hz: f64) -> Option<&ZPoint> {
    let far = |p: &ZPoint| (p.f_hz.ln() - f_hz.ln()).abs();
    points.iter().min_by(|a, b| far(a).total_cmp(&far(b)))
}

/// `Peak`, `Dip`.
pub fn kind(e: Extremum) -> &'static str {
    match e {
        Extremum::Peak => "Peak",
        Extremum::Dip => "Dip",
    }
}

/// What the pointer reads at a point.
fn reading(p: &ZPoint) -> String {
    let what = p
        .extremum
        .map_or(String::new(), |e| format!("{} ", kind(e)));
    format!(
        "{what}{} at {}, phase {:.0}°",
        si(p.z.norm(), "Ohm"),
        si(p.f_hz, "Hz"),
        p.z.arg().to_degrees()
    )
}

/// Draws the chart over the width that is there. `proposed`: a second curve, dashed.
pub fn show(ui: &mut Ui, sweep: &Sweep, proposed: Option<&Sweep>, target: Option<f64>, name: &str) {
    let points = &sweep.points;
    let size = vec2(ui.available_width().max(160.0), HEIGHT);
    let (rect, r) = ui.allocate_exact_size(size, Sense::hover());
    let worst = sweep.worst();
    let more = proposed.map_or(&[][..], |p| &p.points);
    let spoken = format!("{name}: highest {}", reading(&worst));
    r.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Image, true, &spoken));
    let (Some((low, high)), [first, .., last]) =
        (span(points.iter().chain(more), target), &points[..])
    else {
        return;
    };
    let plot = Rect::from_min_max(rect.min + vec2(LEFT, TOP), rect.max - vec2(RIGHT, BOTTOM));
    let x = Axis {
        low: first.f_hz.log10(),
        high: last.f_hz.log10(),
        from: plot.left(),
        to: plot.right(),
    };
    let y = Axis {
        low,
        high,
        from: plot.bottom(),
        to: plot.top(),
    };
    let pal = palette(ui.ctx());
    let painter = ui.painter_at(rect);
    painter.rect_filled(plot, 0.0, pal.bg0);
    grid(ui, &painter, &x, &y, plot);
    if let Some(t) = target {
        for (from, to) in sweep.bands_above(t) {
            let (l, mut r) = (x.at(from), x.at(to));
            if r - l < 2.0 {
                r = l + 2.0;
            }
            let over = Rect::from_min_max(pos2(l, plot.top()), pos2(r, y.at(t)));
            painter.rect_filled(over, 0.0, pal.err.gamma_multiply(0.22));
        }
        let line = Stroke::new(1.5, pal.wrn);
        painter.extend(Shape::dashed_line(
            &[pos2(plot.left(), y.at(t)), pos2(plot.right(), y.at(t))],
            line,
            7.0,
            4.0,
        ));
    }
    let at = |p: &ZPoint| pos2(x.at(p.f_hz), y.at(p.z.norm()));
    let second: Vec<Pos2> = more.iter().map(at).collect();
    painter.extend(Shape::dashed_line(
        &second,
        Stroke::new(1.5, pal.tx),
        5.0,
        3.0,
    ));
    let curve: Vec<Pos2> = points.iter().map(at).collect();
    painter.add(Shape::line(curve, Stroke::new(2.0, pal.ac)));
    for p in points {
        let fill = match p.extremum {
            None => continue,
            Some(Extremum::Peak) => pal.ac,
            Some(Extremum::Dip) => pal.bg0,
        };
        painter.circle(at(p), RING, fill, Stroke::new(1.5, pal.ac));
    }
    // a narrow chart has no room for it; the lines below the chart say it too
    if let Some(t) = target.filter(|_| plot.width() > NAMED) {
        // below the line unless it lies at the bottom
        let below = plot.bottom() - y.at(t) > 18.0;
        let (dy, align) = match below {
            true => (2.0, Align2::RIGHT_TOP),
            false => (-2.0, Align2::RIGHT_BOTTOM),
        };
        let place = pos2(plot.right() - 4.0, y.at(t) + dy);
        let text = format!("Target {}", si(t, "Ohm"));
        let words = painter.layout_no_wrap(text, small(ui), pal.tx);
        let at = align.anchor_size(place, words.size());
        painter.rect_filled(at.expand(2.0), 2.0, pal.bg0);
        painter.galley(at.min, words, pal.tx);
    }
    let over = r.hover_pos().filter(|p| plot.contains(*p));
    let hit = over.and_then(|p| nearest(points, x.value(p.x)));
    if let Some(p) = hit {
        let c = at(p);
        let line = Stroke::new(1.0, pal.tx3);
        painter.vline(c.x, plot.y_range(), line);
        painter.hline(plot.x_range(), c.y, line);
        painter.circle_filled(c, RING, pal.tx);
        r.on_hover_text_at_pointer(reading(p));
    }
}

fn small(ui: &Ui) -> FontId {
    TextStyle::Small.resolve(ui.style())
}

fn grid(ui: &Ui, painter: &egui::Painter, x: &Axis, y: &Axis, plot: Rect) {
    let pal = palette(ui.ctx());
    let fine = Stroke::new(1.0, pal.ln.gamma_multiply(0.45));
    let main = Stroke::new(1.0, pal.ln2);
    let text = |at: Pos2, align: Align2, text: String| {
        let color: Color32 = pal.tx2;
        painter.text(at, align, text, small(ui), color);
    };
    for v in x.minor() {
        painter.vline(x.at(v), plot.y_range(), fine);
    }
    for v in y.minor() {
        painter.hline(plot.x_range(), y.at(v), fine);
    }
    // as many labels as fit
    let every = |axis: &Axis, room: f32| {
        let per = (axis.to - axis.from).abs() / (axis.high - axis.low).max(1e-9) as f32;
        (room / per).ceil().max(1.0) as i32
    };
    let (sx, sy) = (every(x, LABEL), every(y, 14.0));
    let below = plot.bottom() + 4.0;
    let decades: Vec<i32> = x.decades().collect();
    for e in &decades {
        let v = 10f64.powi(*e);
        painter.vline(x.at(v), plot.y_range(), main);
        // the ends are named by themselves when the range has no two powers of ten
        if decades.len() > 1 && e.rem_euclid(sx) == 0 {
            let align = match x.at(v) {
                p if p + LABEL / 2.0 > plot.right() => Align2::RIGHT_TOP,
                _ => Align2::CENTER_TOP,
            };
            let px = x.at(v)
                + if align == Align2::RIGHT_TOP {
                    RIGHT
                } else {
                    0.0
                };
            text(pos2(px, below), align, si(v, "Hz"));
        }
    }
    if decades.len() < 2 {
        let ends = [
            (x.low, plot.left(), Align2::LEFT_TOP),
            (x.high, plot.right(), Align2::RIGHT_TOP),
        ];
        for (e, px, align) in ends {
            text(pos2(px, below), align, si(10f64.powf(e), "Hz"));
        }
    }
    for e in y.decades() {
        let v = 10f64.powi(e);
        painter.hline(plot.x_range(), y.at(v), main);
        if e.rem_euclid(sy) == 0 {
            let at = pos2(plot.left() - 5.0, y.at(v));
            text(at, Align2::RIGHT_CENTER, si(v, "Ohm"));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tr_pdn_ac::Complex64;

    fn point(f_hz: f64, z: f64) -> ZPoint {
        ZPoint {
            f_hz,
            z: Complex64::new(z, 0.0),
            extremum: None,
        }
    }

    #[test]
    fn equal_ratios_are_equal_distances() {
        let a = Axis {
            low: 4.0,
            high: 8.0,
            from: 100.0,
            to: 300.0,
        };
        assert_eq!(a.at(1e4), 100.0);
        assert_eq!(a.at(1e6), 200.0);
        assert!((a.value(250.0) / 1e7 - 1.0).abs() < 1e-6);
        assert_eq!(a.decades().collect::<Vec<_>>(), [4, 5, 6, 7, 8]);
    }

    #[test]
    fn the_axis_holds_the_curve_and_the_target_in_whole_decades() {
        let p = [point(1e3, 0.02), point(1e4, 3.0)];
        assert_eq!(span(p.iter(), None), Some((-2.0, 1.0)));
        assert_eq!(span(p.iter(), Some(0.0005)), Some((-4.0, 1.0)));
        assert_eq!(span([point(1.0, 1.0)].iter(), None), Some((0.0, 1.0)));
        assert_eq!(span([point(1.0, f64::NAN)].iter(), None), None);
    }

    #[test]
    fn the_pointer_reads_the_nearest_point() {
        let p = [point(1e3, 1.0), point(1e4, 2.0), point(1e5, 3.0)];
        assert_eq!(nearest(&p, 2.5e4).unwrap().f_hz, 1e4);
        assert_eq!(nearest(&p, 4e4).unwrap().f_hz, 1e5);
        assert_eq!(reading(&p[0]), "1 Ohm at 1 kHz, phase 0°");
    }
}
