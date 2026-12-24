//! The angle between two lines (kind 2).

use crate::math::{check_points, check_sizes, check_stored, reading, Frame, V};
use crate::text::Label;
use crate::{
    mils, Arc, ArrowPosition, DimError, Drawing, Finding, Measure, StoredText, Style, TextPosition,
};
use tr_model::units::{norm_deg, Angle, Coord, Point};

/// Shortest piece of the arc that stays beside the text, in degrees.
const MIN_PIECE: Angle = 1.0;
/// Below this radius no angular dimension was compared.
const SMALL_RADIUS: f64 = mils(300.0);

/// Angle between two lines (kind 2).
#[derive(Debug, Clone, PartialEq)]
pub struct Angular {
    /// Two points of the first line, then two of the second, each from the vertex outwards.
    pub references: [Point; 4],
    /// Radius of the dimension arc (`RADIUS`).
    pub radius: Coord,
    /// Which of the four angles between the lines (`SECTOR`): 1 between the lines as given, then counter-clockwise.
    pub sector: u8,
    pub stored_text: Option<StoredText>,
    pub style: Style,
}

/// The dimension arc: from `start` counter-clockwise over `sweep` degrees.
struct Sweep {
    center: V,
    radius: f64,
    start: Angle,
    sweep: Angle,
}

impl Sweep {
    /// The point `along` degrees after the start.
    fn at(&self, along: Angle) -> V {
        self.center + V::unit(self.start + along) * self.radius
    }

    fn piece(&self, from: Angle, to: Angle, width: Coord) -> Arc {
        Arc {
            center: self.center.point(),
            radius: self.radius.round() as Coord,
            start: norm_deg(self.start + from),
            sweep: to - from,
            width,
        }
    }

    /// The part of the arc inside the box from (`u`, `v`) of `f` with size `w` by `h`; `None` when they do not meet.
    fn covered(&self, f: &Frame, u: f64, v: f64, w: f64, h: f64) -> Option<(Angle, Angle)> {
        let (cu, cv) = f.local(self.center);
        let r = self.radius;
        let mut cuts = vec![0.0, self.sweep];
        let mut cut = |du: f64, dv: f64| {
            let along = (dv.atan2(du).to_degrees() + f.angle - self.start).rem_euclid(360.0);
            if along < self.sweep {
                cuts.push(along);
            }
        };
        for edge in [u, u + w] {
            let du = edge - cu;
            if du.abs() <= r {
                let half = (r * r - du * du).sqrt();
                cut(du, half);
                cut(du, -half);
            }
        }
        for edge in [v, v + h] {
            let dv = edge - cv;
            if dv.abs() <= r {
                let half = (r * r - dv * dv).sqrt();
                cut(half, dv);
                cut(-half, dv);
            }
        }
        cuts.sort_by(f64::total_cmp);
        // between two neighbouring cuts the arc is either inside the box or outside
        cuts.windows(2)
            .filter(|c| {
                let (pu, pv) = f.local(self.at((c[0] + c[1]) / 2.0));
                pu > u && pu < u + w && pv > v && pv < v + h
            })
            .map(|c| (c[0], c[1]))
            .reduce(|a, b| (a.0, b.1))
    }
}

impl Angular {
    /// Arc, heads, text and handles of the dimension.
    pub fn draw(&self, measure: Measure) -> Result<Drawing, DimError> {
        check_points(&self.references)?;
        check_sizes(&[self.radius])?;
        check_stored(self.stored_text)?;
        self.style.check()?;
        let arc = self.sweep()?;
        let style = &self.style;
        let mut out = Drawing::default();
        out.note(Finding::AngularExtensionLines);
        if self.sector != 1 {
            out.note(Finding::SectorNumbering);
        }
        if arc.radius < SMALL_RADIUS {
            out.note(Finding::SmallRadius);
        }
        style.note_line_width(&mut out);
        style.format.note(&mut out);

        // an Auto text always stands on the arc, with the heads inside
        let outside = style.arrow_position == ArrowPosition::Outside
            && style.text_position != TextPosition::Auto;
        let label = Label::of_style(style.format.angle(arc.sweep), style, measure);
        let corner = self.place(&mut out, &arc, outside, &label);

        let ends = [arc.at(0.0), arc.at(arc.sweep)];
        let turn = if outside { -90.0 } else { 90.0 };
        out.style_head(ends[0], V::unit(arc.start + turn), style);
        out.style_head(ends[1], V::unit(arc.start + arc.sweep - turn), style);
        let w = style.arrow_line_width;
        if outside {
            let half = style.arrow_length as f64 / 2.0;
            if half > arc.radius {
                out.note(Finding::ArrowLongerThanCircle);
            }
            // the arrow length is the chord of the piece
            let tail = 2.0 * (half / arc.radius).min(1.0).asin().to_degrees();
            if tail > 0.0 {
                out.arcs.push(arc.piece(-tail, 0.0, w));
                out.arcs.push(arc.piece(arc.sweep, arc.sweep + tail, w));
            }
        } else {
            let gap = corner.and_then(|(f, u, v)| {
                let gap = style.text_gap as f64;
                let edge = gap + label.stroke;
                let (w, h) = (label.w + 2.0 * gap, label.h + 2.0 * gap);
                arc.covered(&f, u - edge, v - edge, w, h)
            });
            if let Some((from, to)) = gap {
                let short = MIN_PIECE.min(arc.sweep / 2.0);
                out.arcs.push(arc.piece(0.0, from.max(short), w));
                let last = to.min(arc.sweep - short);
                out.arcs.push(arc.piece(last, arc.sweep, w));
            } else {
                out.arcs.push(arc.piece(0.0, arc.sweep, w));
            }
        }
        out.handles = self.references.to_vec();
        out.handles.extend(ends.map(V::point));
        Ok(out)
    }

    /// Vertex, radius and the measured angle.
    fn sweep(&self) -> Result<Sweep, DimError> {
        let [a, b, c, d] = self.references.map(V::of);
        let (p, q) = (b - a, d - c);
        if self.radius == 0 || p.len() < 1.0 || q.len() < 1.0 {
            return Err(DimError::NoDirection);
        }
        let cross = p.cross(q);
        // parallel lines have no vertex
        if cross.abs() <= 1e-9 * p.len() * q.len() {
            return Err(DimError::NoDirection);
        }
        let center = a + p * ((c - a).cross(q) / cross);
        check_points(&[center.point()])?;
        // the four rays counter-clockwise: the angle between the lines as given, then its neighbours
        let (first, second) = if cross > 0.0 { (p, q) } else { (q, p) };
        let rays = [first, second, first * -1.0, second * -1.0];
        let k = match self.sector {
            1..=4 => usize::from(self.sector - 1),
            _ => return Err(DimError::UnknownSector),
        };
        let (from, to) = (rays[k], rays[(k + 1) % 4]);
        Ok(Sweep {
            center,
            radius: self.radius as f64,
            start: from.deg(),
            sweep: from.cross(to).atan2(from.dot(to)).to_degrees(),
        })
    }

    /// Places the text; the result is its frame and corner, `None` for a stored place.
    fn place(
        &self,
        out: &mut Drawing,
        arc: &Sweep,
        outside: bool,
        label: &Label,
    ) -> Option<(Frame, f64, f64)> {
        let gap = self.style.text_gap as f64;
        let tail = self.style.arrow_length as f64;
        let (beyond, within) = if outside { (tail, 0.0) } else { (0.0, tail) };
        let radial = arc.start + arc.sweep / 2.0;
        let middle = arc.at(arc.sweep / 2.0);
        // at one end of the arc, `turn` degrees from the ray there: +90 runs counter-clockwise
        let beside = |out: &mut Drawing, along: Angle, turn: Angle, distance: f64| {
            let dir = arc.start + along + turn;
            Some(label.place_behind(out, arc.at(along), dir, distance + gap))
        };
        match self.style.text_position {
            TextPosition::Right => beside(out, 0.0, -90.0, beyond),
            TextPosition::Left => beside(out, arc.sweep, 90.0, beyond),
            TextPosition::InsideRight => beside(out, 0.0, 90.0, within),
            TextPosition::InsideLeft => beside(out, arc.sweep, -90.0, within),
            TextPosition::UniDirectional => {
                label.place_level(out, middle);
                Some((Frame::new(middle, 0.0), -label.w / 2.0, -label.h / 2.0))
            }
            TextPosition::Manual => {
                label.place_stored(out, self.stored_text);
                out.note(Finding::ManualText);
                None
            }
            on_tangent => {
                let f = Frame::new(middle, reading(radial + 90.0));
                let away = 1.5 * label.h * f.v.dot(V::unit(radial)).signum();
                let shift = match on_tangent {
                    TextPosition::Top => away,
                    TextPosition::Bottom => -away,
                    _ => 0.0,
                };
                let (u, v) = (-label.w / 2.0 - gap, -label.h / 2.0 + shift);
                label.place(out, &f, u, v);
                Some((f, u, v))
            }
        }
    }
}
