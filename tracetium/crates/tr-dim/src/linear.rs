//! Dimensions with a straight dimension line between two extension lines: linear, baseline and linear diameter.

use crate::math::{check_angles, check_points, check_sizes, check_stored, reading, Frame, V};
use crate::text::Label;
use crate::{
    mils, ArrowPosition, DimError, Drawing, Finding, Measure, Reference, StoredText, Style,
    TextPosition,
};
use tr_model::units::{Angle, Coord, Point};

/// Room an Auto text needs between the ends besides its box and two gaps.
const AUTO_ROOM: f64 = mils(80.0);
/// The measured bracket of [`AUTO_ROOM`]: between these the choice was not measured.
const AUTO_ROOM_BRACKET: std::ops::Range<f64> = mils(78.2)..mils(80.4);
/// Line lengths for which one piece of the line did not follow the rule with a TrueType text on it.
const SHORT_LINE: std::ops::RangeInclusive<f64> = mils(120.0)..=mils(160.0);

/// Sine of the smallest slope (30 degrees) for which the gap for a horizontal text was measured; a little less, so that
/// 30 degrees itself counts.
const STEEP: f64 = 0.5 - 1e-9;

/// Distance between two points along a direction (kind 1).
#[derive(Debug, Clone, PartialEq)]
pub struct Linear {
    pub references: [Reference; 2],
    /// A point the dimension line runs through (`X1`, `Y1`).
    pub at: Point,
    /// Direction of the measured distance (`ANGLE`).
    pub angle: Angle,
    pub stored_text: Option<StoredText>,
    pub style: Style,
}

impl Linear {
    /// Lines, heads, text and handles of the dimension.
    pub fn draw(&self, measure: Measure) -> Result<Drawing, DimError> {
        let [a, b] = self.references;
        check_points(&[a.point, b.point, self.at])?;
        check_edges(&self.references)?;
        check_angles(&[self.angle])?;
        check_stored(self.stored_text)?;
        self.style.check()?;
        let mut out = Drawing::default();
        let spans = span(
            &mut out,
            &Span {
                references: self.references,
                at: self.at,
                angle: self.angle,
                stored_text: self.stored_text,
            },
            &self.style,
            measure,
        );
        out.handles = spans.line_ends.into_iter().chain(spans.starts).collect();
        Ok(out)
    }
}

/// One dimension line of a [`Baseline`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BaselineLine {
    /// A point the line runs through (`TEXTLOCATIONSXn`, `TEXTLOCATIONSYn`).
    pub at: Point,
    pub stored_text: Option<StoredText>,
}

/// Distances of several points from the first one, each with its own dimension line (kind 6).
#[derive(Debug, Clone, PartialEq)]
pub struct Baseline {
    /// The base point, then the measured points.
    pub references: Vec<Reference>,
    /// One line for each measured point, in the same order.
    pub lines: Vec<BaselineLine>,
    pub angle: Angle,
    pub style: Style,
}

impl Baseline {
    /// Lines, heads, texts and handles of all distances.
    pub fn draw(&self, measure: Measure) -> Result<Drawing, DimError> {
        let Some((base, measured)) = self.references.split_first() else {
            return Err(DimError::TooFewPoints);
        };
        if measured.is_empty() || measured.len() != self.lines.len() {
            return Err(DimError::TooFewPoints);
        }
        for r in &self.references {
            check_points(&[r.point])?;
        }
        check_edges(&self.references)?;
        check_angles(&[self.angle])?;
        self.style.check()?;
        let mut out = Drawing::default();
        let mut starts = Vec::new();
        let mut ends = Vec::new();
        for (r, l) in measured.iter().zip(&self.lines) {
            check_points(&[l.at])?;
            check_stored(l.stored_text)?;
            let s = span(
                &mut out,
                &Span {
                    references: [*base, *r],
                    at: l.at,
                    angle: self.angle,
                    stored_text: l.stored_text,
                },
                &self.style,
                measure,
            );
            // the base point has one handle however many lines start there
            starts.extend(s.starts.into_iter().skip(usize::from(!starts.is_empty())));
            ends.extend(s.line_ends);
        }
        out.handles = starts.into_iter().chain(ends).collect();
        Ok(out)
    }
}

/// Diameter of a circle measured along a direction, with a line like a linear dimension (kind 9).
#[derive(Debug, Clone, PartialEq)]
pub struct LinearDiameter {
    pub center: Point,
    pub radius: Coord,
    /// Attached to an arc: half its line width ([`Reference::edge`]).
    pub edge: Option<Coord>,
    /// A point the dimension line runs through (`TEXTX`, `TEXTY`).
    pub at: Point,
    pub angle: Angle,
    pub stored_text: Option<StoredText>,
    pub style: Style,
}

impl LinearDiameter {
    /// Lines, heads, text and handles of the dimension.
    pub fn draw(&self, measure: Measure) -> Result<Drawing, DimError> {
        check_points(&[self.center])?;
        check_sizes(&[self.radius])?;
        check_angles(&[self.angle])?;
        let half = V::unit(self.angle) * self.radius as f64;
        let c = V::of(self.center);
        let end = |p: V| Reference {
            point: p.point(),
            edge: self.edge,
        };
        let mut out = Linear {
            references: [end(c - half), end(c + half)],
            at: self.at,
            angle: self.angle,
            stored_text: self.stored_text,
            style: self.style.clone(),
        }
        .draw(measure)?;
        // with the line on the centre both extension lines start at its ends: two handles, not four
        let mut seen = Vec::new();
        out.handles.retain(|h| {
            let new = !seen.contains(h);
            seen.push(*h);
            new
        });
        Ok(out)
    }
}

pub(crate) fn check_edges(references: &[Reference]) -> Result<(), DimError> {
    references
        .iter()
        .try_for_each(|r| check_sizes(&[r.edge.unwrap_or(0)]))
}

/// Free space between a measured point and the start of its line.
pub(crate) fn start_gap(r: &Reference, style: &Style) -> f64 {
    r.edge
        .map_or(0.0, |e| (e + style.extension_pick_gap) as f64)
}

struct Span {
    references: [Reference; 2],
    at: Point,
    angle: Angle,
    stored_text: Option<StoredText>,
}

struct SpanHandles {
    line_ends: [Point; 2],
    starts: [Point; 2],
}

/// On which sides of the dimension line the measured points lie.
fn auto_side(across: [f64; 2]) -> TextPosition {
    // half a unit is only rounding
    let below = across.iter().any(|v| *v < -0.5);
    let above = across.iter().any(|v| *v > 0.5);
    match (below, above) {
        (true, false) => TextPosition::Top,
        (false, true) => TextPosition::Bottom,
        _ => TextPosition::Right,
    }
}

fn span(out: &mut Drawing, d: &Span, style: &Style, measure: Measure) -> SpanHandles {
    let read = Frame::new(V::of(d.at), reading(d.angle));
    let points = d.references.map(|r| read.local(V::of(r.point)));
    let ends = points.map(|(u, _)| read.at(u, 0.0));
    let len = (points[1].0 - points[0].0).abs();
    let zero = len < 1.0;

    // extension lines: from the object to beyond the dimension line; for a point on the line towards the left of ANGLE
    let left = V::unit(d.angle).left().dot(read.v).signum();
    let beyond = style.extension_offset as f64;
    let mut starts = [d.at; 2];
    for (k, r) in d.references.iter().enumerate() {
        let (u, v) = points[k];
        let side = if v.abs() < 0.5 { left } else { -v.signum() };
        let start = v + side * start_gap(r, style);
        let mut end = side * beyond;
        if (end - start) * side < 0.0 {
            // the line stands inside the gap: the extension line crosses it backwards
            end = -end;
        }
        let from = read.at(u, start);
        out.line(from, read.at(u, end), style.extension_line_width);
        starts[k] = from.point();
    }

    let label = Label::of_style(style.format.length(len), style, measure);
    style.format.note(out);
    let first = if points[0].0 <= points[1].0 { 0 } else { 1 };
    let angle = if zero { 0.0 } else { read.angle };
    let line = Frame::new(ends[first], angle);
    line_and_text(
        out,
        &line,
        len,
        auto_side(points.map(|p| p.1)),
        &label,
        d.stored_text,
        style,
    );
    SpanHandles {
        line_ends: ends.map(V::point),
        starts,
    }
}

/// The dimension line with its heads and text; `f` starts at the first end and runs `len` to the second.
fn line_and_text(
    out: &mut Drawing,
    f: &Frame,
    len: f64,
    side: TextPosition,
    label: &Label,
    stored: Option<StoredText>,
    style: &Style,
) {
    let gap = style.text_gap as f64;
    let tail = style.arrow_length as f64;
    let zero = len < 1.0;
    let mut outside = style.arrow_position == ArrowPosition::Outside || zero;
    let mut position = style.text_position;
    if zero {
        out.note(Finding::ZeroLength);
    }
    if position == TextPosition::Auto {
        let room = len - label.w - 2.0 * gap;
        if AUTO_ROOM_BRACKET.contains(&room) {
            out.note(Finding::FitNearLimit);
        }
        if room >= AUTO_ROOM {
            position = TextPosition::Center;
        } else {
            outside = true;
            position = side;
        }
    }

    // text corner along (u) and across (v) the line
    let (beyond, within) = if outside { (tail, 0.0) } else { (0.0, tail) };
    let on = -label.h / 2.0;
    let center = len / 2.0 - label.w / 2.0 - gap;
    let corner = match position {
        TextPosition::Auto | TextPosition::Center => Some((center, on)),
        TextPosition::Top => Some((center, label.h)),
        TextPosition::Bottom => Some((center, -2.0 * label.h)),
        TextPosition::Right => Some((len + beyond + gap, on)),
        TextPosition::Left => Some((-beyond - gap - label.w, on)),
        TextPosition::InsideRight => Some((len - within - gap - label.w, on)),
        TextPosition::InsideLeft => Some((within + gap, on)),
        TextPosition::UniDirectional | TextPosition::Manual => None,
    };
    match corner {
        Some((u, v)) => label.place(out, f, u, v),
        None if position == TextPosition::Manual => label.place_stored(out, stored),
        None => label.place_level(out, f.at(len / 2.0, 0.0)),
    }

    let along = if outside { f.u * -1.0 } else { f.u };
    out.style_head(f.at(0.0, 0.0), along, style);
    out.style_head(f.at(len, 0.0), along * -1.0, style);

    let width = style.arrow_line_width;
    if outside {
        out.line(f.at(-tail, 0.0), f.at(0.0, 0.0), width);
        out.line(f.at(len, 0.0), f.at(len + tail, 0.0), width);
        return;
    }
    let breaks = match position {
        TextPosition::Center | TextPosition::InsideRight | TextPosition::InsideLeft => {
            let u = corner.map_or(center, |c| c.0);
            if label.stroke == 0.0 && position == TextPosition::Center && SHORT_LINE.contains(&len)
            {
                out.note(Finding::ShortLineWithTrueType);
            }
            let start = u - gap - label.stroke;
            (start, start.max(0.0) + label.w + 2.0 * gap)
        }
        TextPosition::UniDirectional => {
            let (before, after) = level_gap(label, f.u, gap);
            // measured: a level line, and a steep one that leaves the box through its lower and upper edge
            let steep = f.u.y.abs() >= STEEP;
            let upright = (before + after) * f.u.y.abs() >= label.h + 2.0 * gap - 1.0;
            if f.u.y != 0.0 && !(steep && upright) {
                out.note(Finding::HorizontalTextOnTiltedLine);
            }
            (len / 2.0 - before, len / 2.0 + after)
        }
        // the text stands beside the line: two halves that meet
        _ => (len / 2.0, len / 2.0),
    };
    if breaks.0 < 0.0 || breaks.1 > len {
        out.note(Finding::TextWiderThanSpace);
    }
    out.line(f.at(0.0, 0.0), f.at(breaks.0.clamp(0.0, len), 0.0), width);
    out.line(f.at(breaks.1.min(len), 0.0), f.at(len, 0.0), width);
}

/// Half the length of a line in direction `dir` through the middle of a horizontal text box.
pub(crate) fn level_half(label: &Label, dir: V) -> f64 {
    let reach = |size: f64, part: f64| {
        if part == 0.0 {
            f64::INFINITY
        } else {
            size / 2.0 / part.abs()
        }
    };
    reach(label.w, dir.x).min(reach(label.h, dir.y))
}

/// How far the gap for a horizontal text in the middle of a line reaches back and forth along the line's direction
/// `dir`. The free box around the text is the measured one: `gap` and one stroke width before the text box to the left
/// and below, and only `gap` less one stroke width behind it.
fn level_gap(label: &Label, dir: V, gap: f64) -> (f64, f64) {
    let (near, far) = (gap + label.stroke, gap - label.stroke);
    let reach = |dir: V| {
        let side = |size: f64, part: f64| {
            let free = if part < 0.0 { near } else { far };
            if part == 0.0 {
                f64::INFINITY
            } else {
                (size / 2.0 + free) / part.abs()
            }
        };
        side(label.w, dir.x).min(side(label.h, dir.y)).max(0.0)
    };
    (reach(dir * -1.0), reach(dir))
}
