//! The words of a dimension and the box they need.

use crate::math::{reading, Frame, V};
use crate::{Drawing, Finding, StoredText, Style, Text, MAX_COORD};
use tr_model::units::{Angle, Coord, UNITS_PER_INCH, UNITS_PER_MIL, UNITS_PER_MM};

/// Size of the drawn words without the stroke width around them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct TextBox {
    pub width: Coord,
    pub height: Coord,
}

/// Measures words in the font and height of the dimension.
pub type Measure<'a> = &'a dyn Fn(&str) -> TextBox;

/// Unit of a shown length (`TEXTDIMENSIONUNIT`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Unit {
    Mils,
    Inches,
    #[default]
    Millimeters,
    Centimeters,
    Meters,
}

/// How a value becomes words.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ValueFormat {
    pub prefix: String,
    /// `TEXTSUFFIX`; holds the unit when one is shown.
    pub suffix: String,
    pub unit: Unit,
    /// Decimals, at most five.
    pub precision: u32,
    /// Only prefix and suffix are shown, without the value.
    pub no_value: bool,
}

/// Decimals of the finest step a value is rounded to first, so that a half in the last shown place rounds up although
/// `f64` holds it a little below.
const FINE_DECIMALS: u32 = 5;
/// Part of a degree that is only the noise of `f64`: an exact 90 degrees stays 90 when the value is cut.
const ANGLE_NOISE: f64 = 1e-9;

impl ValueFormat {
    /// The words of a length, rounded.
    pub fn length(&self, len: f64) -> String {
        let per = match self.unit {
            Unit::Mils => UNITS_PER_MIL as f64,
            Unit::Inches => UNITS_PER_INCH as f64,
            Unit::Millimeters => UNITS_PER_MM as f64,
            Unit::Centimeters => 10.0 * UNITS_PER_MM as f64,
            Unit::Meters => 1000.0 * UNITS_PER_MM as f64,
        };
        let prec = self.precision.min(FINE_DECIMALS);
        let fine = (len.abs() / per * 1e5).round() as i128;
        let step = 10i128.pow(FINE_DECIMALS - prec);
        self.dress((fine + step / 2) / step, prec)
    }

    /// The words of an angle in degrees: cut after the last decimal, not rounded.
    pub fn angle(&self, deg: Angle) -> String {
        let prec = self.precision.min(FINE_DECIMALS);
        let scale = 10f64.powi(prec as i32);
        self.dress(((deg.abs() + ANGLE_NOISE) * scale).floor() as i128, prec)
    }

    fn dress(&self, value: i128, prec: u32) -> String {
        if self.no_value {
            return format!("{}{}", self.prefix, self.suffix);
        }
        let scale = 10i128.pow(prec);
        let number = if prec == 0 {
            value.to_string()
        } else {
            format!("{}.{:0w$}", value / scale, value % scale, w = prec as usize)
        };
        format!("{}{number}{}", self.prefix, self.suffix)
    }

    pub(crate) fn note(&self, out: &mut Drawing) {
        if !self.prefix.is_empty() {
            out.note(Finding::PrefixText);
        }
        if self.precision > FINE_DECIMALS {
            out.note(Finding::Precision);
        }
    }
}

/// Height of a digit of the stroke font in text heights.
const STROKE_DIGIT: f64 = 0.99968;

/// A character of the DEFAULT stroke font: its step to the next character and the width of its strokes, in sixths of
/// the digit height. `None` for a character whose box was not measured.
fn stroke_steps(c: char) -> Option<(u32, u32)> {
    Some(match c {
        '.' | '°' => (5, 1),
        '1' | 'I' | 'f' | 'i' | 'l' | 't' => (5, 2),
        'j' => (6, 2),
        'k' | 'r' => (6, 3),
        '0'..='9' | 'A'..='Z' | 'a'..='z' | ' ' | 'ø' => (6, 4),
        _ => return None,
    })
}

/// The box of `words` in the DEFAULT stroke font at `text_height`: letters, digits, points, spaces and the degree and
/// diameter signs. `None` for other characters and for words without a digit or a tall letter, their boxes were not
/// measured.
pub fn stroke_box(words: &str, text_height: Coord) -> Option<TextBox> {
    let tall = |c: char| c.is_ascii_digit() || c.is_ascii_uppercase() || "bdfhkl".contains(c);
    if !words.contains(tall) {
        return None;
    }
    let (mut width, mut at) = (0, 0);
    for c in words.chars() {
        let (step, strokes) = stroke_steps(c)?;
        width = at + strokes;
        at += step;
    }
    // measured on the "g" of a leader and on the degree sign of an angle; never both in one text
    let height = match (
        words.contains(['g', 'j', 'p', 'q', 'y']),
        words.contains('°'),
    ) {
        (true, true) => return None,
        (true, false) => 8,
        (false, true) => 7,
        (false, false) => 6,
    };
    let sixth = STROKE_DIGIT * text_height as f64 / 6.0;
    Some(TextBox {
        width: (f64::from(width) * sixth).round() as Coord,
        height: (f64::from(height) * sixth).round() as Coord,
    })
}

/// Words with the box around their strokes, ready to be placed.
#[derive(Debug, Clone)]
pub(crate) struct Label {
    words: String,
    /// Box width and height with the stroke width on every side.
    pub w: f64,
    pub h: f64,
    pub stroke: f64,
    height: Coord,
    stroke_width: Coord,
}

impl Label {
    pub fn new(words: String, height: Coord, stroke_width: Coord, measure: Measure) -> Self {
        // measured: no words leave a gap as if their box had no size and no stroke
        let (b, stroke_width) = match words.is_empty() {
            true => (TextBox::default(), 0),
            false => (measure(&words), stroke_width),
        };
        let side = |v: Coord| (v.clamp(0, MAX_COORD) + 2 * stroke_width) as f64;
        Self {
            w: side(b.width),
            h: side(b.height),
            stroke: stroke_width as f64,
            words,
            height,
            stroke_width,
        }
    }

    pub fn of_style(words: String, style: &Style, measure: Measure) -> Self {
        Self::new(words, style.text_height, style.text_stroke, measure)
    }

    /// Puts the text with its corner at (`u`, `v`) of `frame`, along the frame.
    pub fn place(&self, out: &mut Drawing, frame: &Frame, u: f64, v: f64) {
        self.put(out, frame.at(u, v).point(), frame.angle);
    }

    fn put(&self, out: &mut Drawing, corner: tr_model::units::Point, angle: Angle) {
        out.texts.push(Text {
            words: self.words.clone(),
            corner,
            angle,
            height: self.height,
            stroke_width: self.stroke_width,
        });
    }

    /// Puts the text horizontally with the middle of its box at `middle`.
    pub fn place_level(&self, out: &mut Drawing, middle: V) {
        self.place(out, &Frame::new(middle, 0.0), -self.w / 2.0, -self.h / 2.0);
    }

    /// Puts the text along `dir` (degrees), `distance` behind `end`, centred across; it reads in the reading direction.
    /// The result is the frame and the corner in it.
    pub fn place_behind(
        &self,
        out: &mut Drawing,
        end: V,
        dir: Angle,
        distance: f64,
    ) -> (Frame, f64, f64) {
        let frame = Frame::new(end, reading(dir));
        let forward = frame.u.dot(V::unit(dir)) > 0.0;
        let u = if forward {
            distance
        } else {
            -distance - self.w
        };
        let v = -self.h / 2.0;
        self.place(out, &frame, u, v);
        (frame, u, v)
    }

    /// Puts the text horizontally beside `end`: right of it for `to_right`, else left, `gap` away, centred in height.
    pub fn place_beside(&self, out: &mut Drawing, end: V, to_right: bool, gap: f64) {
        let u = if to_right { gap } else { -gap - self.w };
        self.place(out, &Frame::new(end, 0.0), u, -self.h / 2.0);
    }

    /// Puts the text at its stored place, or reports that there is none.
    pub fn place_stored(&self, out: &mut Drawing, stored: Option<StoredText>) {
        match stored {
            Some(s) => self.put(out, s.corner, s.angle),
            None => out.note(Finding::ManualTextMissing),
        }
    }
}
