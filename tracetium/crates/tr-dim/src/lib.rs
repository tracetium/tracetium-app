//! Geometry of the ten board dimension kinds: from the values of a dimension record to the lines, arcs, arrow heads,
//! texts and handles that are drawn for it. No file and no UI code.
//!
//! A RefEDA board stores nine of the ten kinds as a record only and draws them again on load, so a reader has to
//! compute the same picture. The rules here were measured on dimensions with changed settings; what was not measured is
//! named by a [`Finding`] in the result. A part that no rule covers is left out, never guessed.
//!
//! Lengths and positions are in internal units ([`tr_model::units`]), angles in degrees counter-clockwise. The text box
//! depends on the font, so every kind with a text takes a function that measures the words ([`Measure`]);
//! [`stroke_box`] is that measure for digits in the stroke font.
//!
//! Terms: the *text corner* is the lower left corner of the text box in the direction of the text. The *reading
//! direction* of a line is its angle turned into (-90, 90], so no text stands on its head.

mod angular;
mod fixed;
mod linear;
mod math;
mod pointed;
mod text;

use tr_model::units::{Angle, Coord, Point, UNITS_PER_MIL};

pub use angular::Angular;
pub use fixed::{Center, Standard, StandardStyle};
pub use linear::{Baseline, BaselineLine, Linear, LinearDiameter};
pub use pointed::{Datum, DatumItem, Leader, Radial, RadialDiameter};
pub use text::{stroke_box, Measure, TextBox, Unit, ValueFormat};

/// Largest position or size a dimension may have (10 km). Up to here `f64` holds every internal unit exactly.
pub const MAX_COORD: Coord = 1_000_000_000_000_000;

/// Where the text of a dimension stands (`TEXTPOSITION`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TextPosition {
    /// On the line when there is room for it, else beside the line.
    #[default]
    Auto,
    Center,
    Top,
    Bottom,
    Right,
    Left,
    InsideRight,
    InsideLeft,
    /// Horizontal whatever the direction of the line.
    UniDirectional,
    /// The stored place ([`StoredText`]).
    Manual,
}

impl TextPosition {
    /// The position of a stored word; `None` for a word that is not one of the ten.
    pub fn from_word(word: &str) -> Option<Self> {
        Some(match word.trim() {
            "Auto" => Self::Auto,
            "Center" => Self::Center,
            "Top" => Self::Top,
            "Bottom" => Self::Bottom,
            "Right" => Self::Right,
            "Left" => Self::Left,
            "InsideRight" => Self::InsideRight,
            "InsideLeft" => Self::InsideLeft,
            "UniDirectional" => Self::UniDirectional,
            "Manual" => Self::Manual,
            _ => return None,
        })
    }
}

/// On which side of the measured ends the arrow heads stand (`ARROWPOSITION`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ArrowPosition {
    #[default]
    Inside,
    Outside,
}

/// The settings that several kinds share, as stored in the record.
#[derive(Debug, Clone, PartialEq)]
pub struct Style {
    pub text_position: TextPosition,
    /// `TEXTHEIGHT`.
    pub text_height: Coord,
    /// `TEXTGAP`: free space between the text box and the line.
    pub text_gap: Coord,
    /// Stroke width of the text (`TEXTLINEWIDTH`); 0 for a TrueType text.
    pub text_stroke: Coord,
    pub arrow_position: ArrowPosition,
    /// `ARROWSIZE`: length of a head along the line, its half width is a third of it.
    pub arrow_size: Coord,
    /// `ARROWLENGTH`: length of the line behind an outside head.
    pub arrow_length: Coord,
    /// `ARROWLINEWIDTH`: width of the heads and of the dimension line.
    pub arrow_line_width: Coord,
    /// `EXTENSIONOFFSET`: how far an extension line runs beyond the dimension line.
    pub extension_offset: Coord,
    /// `EXTENSIONLINEWIDTH`.
    pub extension_line_width: Coord,
    /// `EXTENSIONPICKGAP`: free space between an attached object and its extension line.
    pub extension_pick_gap: Coord,
    pub format: ValueFormat,
}

/// A measured point of a dimension.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Reference {
    pub point: Point,
    /// Attached to an object: distance from the point to the edge of that object in the direction of the extension
    /// line. `None` for a point that belongs to no object, its extension line starts exactly there.
    pub edge: Option<Coord>,
}

impl Reference {
    /// A point that belongs to no object.
    pub fn free(point: Point) -> Self {
        Self { point, edge: None }
    }
}

/// The text place a record stores (`TEXTnX`, `TEXTnY`, `TEXTnANGLE`), used by [`TextPosition::Manual`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StoredText {
    pub corner: Point,
    pub angle: Angle,
}

/// A straight line of a dimension.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Line {
    pub start: Point,
    pub end: Point,
    pub width: Coord,
}

/// An arc of an angular dimension, counter-clockwise from `start` over `sweep` degrees.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Arc {
    pub center: Point,
    pub radius: Coord,
    pub start: Angle,
    pub sweep: Angle,
    pub width: Coord,
}

/// An arrow head: two lines from the tip to the wings.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Head {
    pub tip: Point,
    pub wings: [Point; 2],
    pub width: Coord,
}

/// A text of a dimension.
#[derive(Debug, Clone, PartialEq)]
pub struct Text {
    pub words: String,
    /// Lower left corner of the text box in the direction of the text.
    pub corner: Point,
    pub angle: Angle,
    /// `TEXTHEIGHT` of the record.
    pub height: Coord,
    /// Stroke width, 0 for a TrueType text.
    pub stroke_width: Coord,
}

/// What is drawn for a dimension, and what about it is not certain.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Drawing {
    pub lines: Vec<Line>,
    pub arcs: Vec<Arc>,
    pub heads: Vec<Head>,
    pub texts: Vec<Text>,
    /// Points where a selected dimension can be dragged.
    pub handles: Vec<Point>,
    /// Settings or cases whose picture was not measured; each at most once.
    pub findings: Vec<Finding>,
}

impl Drawing {
    /// Every straight stroke: the lines, then two for each head.
    pub fn strokes(&self) -> impl Iterator<Item = Line> + '_ {
        let heads = self.heads.iter().flat_map(|h| {
            h.wings.map(|w| Line {
                start: h.tip,
                end: w,
                width: h.width,
            })
        });
        self.lines.iter().copied().chain(heads)
    }

    fn note(&mut self, f: Finding) {
        if !self.findings.contains(&f) {
            self.findings.push(f);
        }
    }
}

/// A case whose picture was not measured or is known to differ. The rest of the drawing follows the measured rules.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Finding {
    /// The measured length is zero: drawn by the general rule, never compared.
    ZeroLength,
    /// The room for the text is so close to the limit that text and arrows may stand on the other side.
    FitNearLimit,
    /// A short line with a TrueType text on it: one piece of the line may end elsewhere.
    ShortLineWithTrueType,
    /// The text is wider than the space between the arrows: the gap in the line may be elsewhere.
    TextWiderThanSpace,
    /// A horizontal text on a line that is not horizontal: the gap in the line was not measured.
    HorizontalTextOnTiltedLine,
    /// A stored text place in a kind where the lines around it were not measured.
    ManualText,
    /// The record asks for a stored text place but holds none: the text is left out.
    ManualTextMissing,
    /// Arrow and extension lines have different widths; which one the dimension line takes was not measured.
    DimensionLineWidth,
    /// A text with a prefix was not measured.
    PrefixText,
    /// More decimals than a record can ask for; the text has five.
    Precision,
    /// The numbering of the four sectors was not measured beyond "neighbours differ by one".
    SectorNumbering,
    /// The extension lines of an angular dimension were not measured and are left out.
    AngularExtensionLines,
    /// Angular dimensions with a radius below 300 mil were not compared.
    SmallRadius,
    /// The lines behind outside heads are longer than the circle allows.
    ArrowLongerThanCircle,
    /// The shape around a leader text was not measured and is left out.
    LeaderShape,
    /// The dot of a leader was not measured; an arrow head is drawn.
    LeaderDot,
    /// A datum value on the negative side of the first point: its sign was not measured.
    DatumSide,
    /// A datum point lies on the text row, so its line has no direction: line and text are left out.
    DatumPointOnRow,
}

/// Why nothing can be drawn for a record.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DimError {
    /// A position beyond [`MAX_COORD`], a negative size or an angle that is not a number.
    OutOfRange,
    /// Two points that give the direction are the same, or two lines never meet.
    NoDirection,
    /// Fewer points than the kind needs.
    TooFewPoints,
    /// A sector other than 1 to 4.
    UnknownSector,
}

impl std::fmt::Display for DimError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::OutOfRange => "a position, size or angle of the dimension is out of range",
            Self::NoDirection => "the points of the dimension give no direction",
            Self::TooFewPoints => "the dimension has too few points",
            Self::UnknownSector => "the sector of the angular dimension is not 1 to 4",
        })
    }
}

impl std::error::Error for DimError {}

/// `mils` as an `f64` length in internal units.
const fn mils(mils: f64) -> f64 {
    mils * UNITS_PER_MIL as f64
}

impl Style {
    fn check(&self) -> Result<(), DimError> {
        math::check_sizes(&[
            self.text_height,
            self.text_gap,
            self.text_stroke,
            self.arrow_size,
            self.arrow_length,
            self.arrow_line_width,
            self.extension_offset,
            self.extension_line_width,
            self.extension_pick_gap,
        ])
    }

    fn note_line_width(&self, out: &mut Drawing) {
        if self.arrow_line_width != self.extension_line_width {
            out.note(Finding::DimensionLineWidth);
        }
    }
}
