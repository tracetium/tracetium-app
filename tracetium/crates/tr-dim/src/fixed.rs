//! The two simple kinds: the cross of a circle centre and the standard dimension.

use crate::math::{check_angles, check_points, check_sizes, reading, Frame, V};
use crate::text::Label;
use crate::{mils, DimError, Drawing, Finding, Measure};
use tr_model::units::{to_mil, Angle, Coord, Point};

/// Free space between text and line of a standard dimension; the record's `TEXTGAP` has no effect there.
const STANDARD_GAP: f64 = mils(10.0);
/// Length of the line behind the outside heads of a standard dimension.
const STANDARD_TAIL: f64 = mils(100.0);
/// Room beside the text from which a standard dimension keeps the text on its line.
const STANDARD_ROOM: f64 = mils(100.0);
/// The measured bracket of [`STANDARD_ROOM`]: below no, above yes.
const STANDARD_ROOM_BRACKET: std::ops::Range<f64> = mils(73.0)..mils(113.0);

/// Cross through the centre of a circle (kind 7).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Center {
    pub center: Point,
    /// Length of each of the two lines (`HEIGHT`).
    pub size: Coord,
    pub angle: Angle,
    /// `LINEWIDTH`.
    pub line_width: Coord,
}

impl Center {
    /// The two lines, the centre and the four ends as handles.
    pub fn draw(&self) -> Result<Drawing, DimError> {
        check_points(&[self.center])?;
        check_sizes(&[self.size, self.line_width])?;
        check_angles(&[self.angle])?;
        let f = Frame::new(V::of(self.center), self.angle);
        let r = self.size as f64 / 2.0;
        let ends = [f.at(r, 0.0), f.at(0.0, r), f.at(-r, 0.0), f.at(0.0, -r)];
        let mut out = Drawing::default();
        out.line(ends[2], ends[0], self.line_width);
        out.line(ends[3], ends[1], self.line_width);
        out.handles.push(self.center);
        out.handles.extend(ends.map(V::point));
        Ok(out)
    }
}

/// How a standard dimension shows its unit (`STYLE`). The value is in mils in all four.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum StandardStyle {
    /// `795`
    #[default]
    None,
    /// `795mil`
    Normal,
    /// `795 (mil)`
    Brackets,
    /// `795`, without the unit like [`StandardStyle::None`]
    Inches,
}

/// Distance between two points with fixed proportions (kind 8).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Standard {
    /// `X1`, `Y1`.
    pub start: Point,
    /// `X2`, `Y2`.
    pub end: Point,
    /// Half length of the ticks at both ends (`HEIGHT`).
    pub tick: Coord,
    /// `LINEWIDTH`.
    pub line_width: Coord,
    pub text_height: Coord,
    /// Stroke width of the text (`TEXTWIDTH`).
    pub text_stroke: Coord,
    pub style: StandardStyle,
}

impl Standard {
    /// Lines, heads, text and the two handles of the dimension.
    pub fn draw(&self, measure: Measure) -> Result<Drawing, DimError> {
        check_points(&[self.start, self.end])?;
        check_sizes(&[
            self.tick,
            self.line_width,
            self.text_height,
            self.text_stroke,
        ])?;
        let (a, b) = (V::of(self.start), V::of(self.end));
        let len = (b - a).len();
        let mut out = Drawing {
            handles: vec![self.start, self.end],
            ..Drawing::default()
        };
        let forward = V::unit(reading((b - a).deg())).dot(b - a) >= 0.0;
        let f = Frame::new(if forward { a } else { b }, reading((b - a).deg()));
        if len < 1.0 {
            out.note(Finding::ZeroLength);
        }

        let value = to_mil(len.round() as Coord).round();
        let words = match self.style {
            StandardStyle::None | StandardStyle::Inches => format!("{value}"),
            StandardStyle::Normal => format!("{value}mil"),
            StandardStyle::Brackets => format!("{value} (mil)"),
        };
        let label = Label::new(words, self.text_height, self.text_stroke, measure);
        let room = len - label.w;
        if room > STANDARD_ROOM_BRACKET.start && room < STANDARD_ROOM_BRACKET.end {
            out.note(Finding::FitNearLimit);
        }
        let inside = room >= STANDARD_ROOM;

        let (w, tick) = (self.line_width, self.tick as f64);
        for u in [0.0, len] {
            out.line(f.at(u, -tick), f.at(u, tick), w);
        }
        let along = if inside { f.u } else { f.u * -1.0 };
        let head = self.text_height as f64;
        out.head(f.at(0.0, 0.0), along, head, w);
        out.head(f.at(len, 0.0), along * -1.0, head, w);
        let u = room / 2.0;
        if inside {
            out.line(f.at(0.0, 0.0), f.at(u - STANDARD_GAP, 0.0), w);
            let after = u + label.w + STANDARD_GAP;
            out.line(f.at(after, 0.0), f.at(len, 0.0), w);
            label.place(&mut out, &f, u, -label.h / 2.0);
        } else {
            out.line(f.at(-STANDARD_TAIL, 0.0), f.at(0.0, 0.0), w);
            out.line(f.at(len, 0.0), f.at(len + STANDARD_TAIL, 0.0), w);
            label.place(&mut out, &f, u, -2.0 * label.h);
        }
        Ok(out)
    }
}
