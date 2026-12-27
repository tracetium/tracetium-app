//! Kinds whose line leads to a text: radial, radial diameter, leader and datum.

use crate::linear::{level_half, start_gap};
use crate::math::{check_angles, check_points, check_sizes, check_stored, reading, snap, Frame, V};
use crate::text::Label;
use crate::{
    ArrowPosition, DimError, Drawing, Finding, Measure, Reference, StoredText, Style, TextPosition,
};
use tr_model::units::{Angle, Coord, Point};

/// Radius of an arc with a bent line to the text (kind 3).
#[derive(Debug, Clone, PartialEq)]
pub struct Radial {
    pub center: Point,
    pub radius: Coord,
    /// `REFERENCE1POINT`: gives direction and distance of the knee.
    pub knee: Point,
    /// `TEXTX`, `TEXTY`: gives direction and length of the second part of the line.
    pub text_at: Point,
    /// Both directions are rounded to a multiple of this (`ANGLESTEP`), 0 for any direction.
    pub angle_step: Angle,
    pub stored_text: Option<StoredText>,
    pub style: Style,
}

/// Diameter of an arc: a [`Radial`] with a second head on the opposite side (kind 10).
#[derive(Debug, Clone, PartialEq)]
pub struct RadialDiameter(pub Radial);

impl Radial {
    /// Lines, head, text and handles of the dimension.
    pub fn draw(&self, measure: Measure) -> Result<Drawing, DimError> {
        self.draw_kind(measure, false)
    }

    fn draw_kind(&self, measure: Measure, diameter: bool) -> Result<Drawing, DimError> {
        check_points(&[self.center, self.knee, self.text_at])?;
        check_sizes(&[self.radius])?;
        check_angles(&[self.angle_step])?;
        check_stored(self.stored_text)?;
        self.style.check()?;
        let style = &self.style;
        let c = V::of(self.center);
        let ray = V::of(self.knee) - c;
        if ray.len() < 1.0 {
            return Err(DimError::NoDirection);
        }
        let first = snap(ray.deg(), self.angle_step);
        let d = V::unit(first);
        let knee = c + d * ray.len();
        let rest = V::of(self.text_at) - knee;
        // a text point on the knee: the line has no second part and the text follows the first
        let second = if rest.len() < 1.0 {
            first
        } else {
            snap(rest.deg(), self.angle_step)
        };
        let end = knee + V::unit(second) * rest.len();

        let mut out = Drawing::default();
        let r = self.radius as f64;
        let w = style.arrow_line_width;
        let back = d * -1.0;
        let tip = c + d * r;
        let opposite = c - d * r;
        if style.arrow_position == ArrowPosition::Outside {
            out.style_head(tip, d, style);
            out.line(tip, knee, w);
            if diameter {
                out.style_head(opposite, back, style);
                let tail = back * style.arrow_length as f64;
                out.line(opposite, opposite + tail, w);
            }
        } else {
            out.style_head(tip, back, style);
            out.line(c, knee, w);
            if diameter {
                out.style_head(opposite, d, style);
                out.line(c, opposite, w);
            }
        }
        out.line(knee, end, w);

        let value = if diameter { 2.0 * r } else { r };
        let label = Label::of_style(style.format.length(value), style, measure);
        style.format.note(&mut out);
        let gap = style.text_gap as f64;
        match style.text_position {
            TextPosition::Manual => {
                label.place_stored(&mut out, self.stored_text);
                out.note(Finding::ManualText);
            }
            TextPosition::UniDirectional => {
                label.place_beside(&mut out, end, V::unit(second).x > 0.0, gap);
            }
            _ => {
                label.place_behind(&mut out, end, second, gap);
            }
        }
        out.handles = [tip, knee, end].map(V::point).to_vec();
        Ok(out)
    }
}

impl RadialDiameter {
    /// Lines, both heads, text and handles of the dimension.
    pub fn draw(&self, measure: Measure) -> Result<Drawing, DimError> {
        self.0.draw_kind(measure, true)
    }
}

/// What stands behind the end of a leader.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LeaderShape {
    /// `ROUND`
    Circle,
    /// `RECTANGLE`
    Square,
}

/// A free text with a line that points at something (kind 4).
#[derive(Debug, Clone, PartialEq)]
pub struct Leader {
    /// From the arrow head to the text.
    pub points: Vec<Point>,
    /// The first point is attached to an object: the head stays `EXTENSIONPICKGAP` away from it.
    pub attached: bool,
    pub words: String,
    /// Used with [`TextPosition::Manual`].
    pub stored_text: Option<StoredText>,
    /// The shape behind the end of the line (`SHAPE`), around the text.
    pub shape: Option<LeaderShape>,
    /// Diameter of the shape, or the side of a square (`HEIGHT`).
    pub shape_size: Coord,
    /// Diameter of the dot drawn instead of the head (`DOT`, `DOTSIZE`).
    pub dot: Option<Coord>,
    pub style: Style,
}

impl Leader {
    /// Lines, head, text and handles. The shape and the text run along the last line,
    /// with `UniDirectional` they stand level beside its end.
    pub fn draw(&self, measure: Measure) -> Result<Drawing, DimError> {
        check_points(&self.points)?;
        check_stored(self.stored_text)?;
        check_sizes(&[self.shape_size, self.dot.unwrap_or(0)])?;
        self.style.check()?;
        let mut path: Vec<V> = self.points.iter().map(|p| V::of(*p)).collect();
        path.dedup();
        let [first, second, ..] = path[..] else {
            return Err(if self.points.len() < 2 {
                DimError::TooFewPoints
            } else {
                DimError::NoDirection
            });
        };
        let style = &self.style;
        let dir = (second - first) * (1.0 / (second - first).len());
        let tip = if self.attached {
            first + dir * style.extension_pick_gap as f64
        } else {
            first
        };
        path[0] = tip;
        let mut out = Drawing::default();
        match self.dot {
            // a circle half as wide as its own diameter is a full disc
            Some(size) => out.circle(tip, size / 4, size / 2),
            None => out.style_head(tip, dir, style),
        }
        for pair in path.windows(2) {
            out.line(pair[0], pair[1], style.arrow_line_width);
        }
        if let [.., before, last] = path[..] {
            let label = Label::of_style(self.words.clone(), style, measure);
            // a head that reaches the end of the only line leaves it without a way of its own: the stored line gives it
            let along = if self.attached
                && path.len() == 2
                && (second - first).len() <= style.extension_pick_gap as f64
            {
                out.note(Finding::LeaderTipAtEnd);
                dir
            } else {
                (last - before) * (1.0 / (last - before).len())
            };
            // the way on from the end of the line, for the shape and the text
            let way = match style.text_position {
                TextPosition::UniDirectional if along.x > 0.0 => V { x: 1.0, y: 0.0 },
                TextPosition::UniDirectional => V { x: -1.0, y: 0.0 },
                _ => along,
            };
            let half = way * (self.shape_size as f64 / 2.0);
            if let Some(shape) = self.shape {
                self.draw_shape(&mut out, shape, last + half, half);
            }
            if style.text_position == TextPosition::Manual {
                label.place_stored(&mut out, self.stored_text);
                if self.shape.is_some() {
                    out.note(Finding::ManualText);
                }
            } else if self.shape.is_some() {
                let f = Frame::new(last + half, reading(way.deg()));
                // measured: the text gap is left out of the middle in front of the text only
                let u = -label.w / 2.0 - style.text_gap as f64;
                label.place(&mut out, &f, u, -label.h / 2.0);
            } else {
                label.place_behind(&mut out, last, way.deg(), style.text_gap as f64);
            }
        }
        // the dragged points are the stored ones, a point that repeats included
        out.handles = self.points.clone();
        out.handles[0] = tip.point();
        Ok(out)
    }
}

impl Leader {
    /// `half` leads from the end of the line to the middle.
    fn draw_shape(&self, out: &mut Drawing, shape: LeaderShape, middle: V, half: V) {
        let w = self.style.arrow_line_width;
        match shape {
            LeaderShape::Circle => out.circle(middle, self.shape_size / 2, w),
            LeaderShape::Square => {
                let side = half.left();
                let corners = [
                    middle - half - side,
                    middle + half - side,
                    middle + half + side,
                    middle - half + side,
                ];
                for k in 0..4 {
                    out.line(corners[k], corners[(k + 1) % 4], w);
                }
            }
        }
    }
}

/// One point of a [`Datum`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DatumItem {
    pub reference: Reference,
    pub stored_text: Option<StoredText>,
}

/// Distances of points from the first one, each written at the end of its own line (kind 5).
#[derive(Debug, Clone, PartialEq)]
pub struct Datum {
    pub items: Vec<DatumItem>,
    /// A point of the row where the lines end (`TEXTX`, `TEXTY`).
    pub row: Point,
    /// Direction of the row, which is the measured direction (`ANGLE`).
    pub angle: Angle,
    pub style: Style,
}

impl Datum {
    /// A line and a text for every point. Arrow settings have no effect on this kind, there are no heads.
    pub fn draw(&self, measure: Measure) -> Result<Drawing, DimError> {
        let Some(zero) = self.items.first() else {
            return Err(DimError::TooFewPoints);
        };
        for i in &self.items {
            check_points(&[i.reference.point])?;
            check_sizes(&[i.reference.edge.unwrap_or(0)])?;
            check_stored(i.stored_text)?;
        }
        check_points(&[self.row])?;
        check_angles(&[self.angle])?;
        self.style.check()?;
        let style = &self.style;
        let gap = style.text_gap as f64;
        let row = Frame::new(V::of(self.row), self.angle);
        let base = row.local(V::of(zero.reference.point)).0;
        let mut out = Drawing::default();
        style.format.note(&mut out);
        for i in &self.items {
            let p = V::of(i.reference.point);
            let (u, v) = row.local(p);
            if v.abs() < 1.0 {
                out.note(Finding::DatumPointOnRow);
                continue;
            }
            let turn = if v < 0.0 { 90.0 } else { -90.0 };
            let dir = V::unit(self.angle + turn);
            let end = row.at(u, 0.0);
            let start = p + dir * start_gap(&i.reference, style);
            out.line(start, end, style.extension_line_width);
            out.handles.extend([start.point(), end.point()]);

            // a distance has no sign, whichever side of the first point it is on
            let label = Label::of_style(style.format.length(u - base), style, measure);
            match style.text_position {
                TextPosition::Manual => {
                    label.place_stored(&mut out, i.stored_text);
                    out.note(Finding::ManualText);
                }
                TextPosition::UniDirectional => {
                    let away = gap + level_half(&label, dir);
                    label.place_level(&mut out, end + dir * away);
                }
                _ => {
                    label.place_behind(&mut out, end, self.angle + turn, gap);
                }
            }
        }
        Ok(out)
    }
}
