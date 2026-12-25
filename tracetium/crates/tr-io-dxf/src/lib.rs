//! # tr-io-dxf – read an ASCII DXF drawing and place it on a board (File › Import › DXF)
//!
//! Clean room: written from the public DXF reference (group codes). Two steps:
//! * [`read`] / [`read_file`]: the file as a [`Drawing`] in the units of the file – lines, arcs, circles, polylines with
//!   their arcs, single-line and paragraph texts. Everything else (blocks, splines, ellipses, dimensions, hatches …) is
//!   counted in [`Drawing::left_out`], never dropped silently.
//! * [`plan`]: the drawing in board units on board layers ([`Options`]), with the closed outlines of the layers that
//!   give the board shape. Nothing is changed on a board here; the caller places the [`Plan`].
//!
//! A damaged file ends in an error or in a note, never in a panic: every number is parsed and bounded, no count from
//! the file is trusted, and the time is linear in the size of the file ([`MAX_FILE`]).
mod groups;
mod plan;
mod read;
mod text;

pub use plan::{
    plan, plan_with, BoardShape, Limits, Options, Place, Plan, PlannedArc, PlannedText,
    PlannedTrack, ShapeProblem, Target,
};
pub use read::{read, read_file};

use std::collections::BTreeMap;

/// The largest file that is read.
pub const MAX_FILE: u64 = 64 * 1024 * 1024;
/// The most layers a drawing may use.
pub const MAX_LAYERS: usize = 4096;
/// The longest line of text that is read, in characters: what a text of a board file holds.
pub const MAX_TEXT: usize = 255;

/// Why a file is not read at all.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DxfError {
    /// The file cannot be opened or read.
    Io(String),
    /// Larger than [`MAX_FILE`] (bytes of the file).
    TooLarge(u64),
    /// The binary form of the format.
    Binary,
    /// A DWG drawing, not a DXF one.
    Dwg,
    /// No DXF: the reason.
    NotDxf(String),
    /// More than [`MAX_LAYERS`] layers.
    TooManyLayers,
}

impl std::fmt::Display for DxfError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            DxfError::Io(e) => write!(f, "The file cannot be read: {e}"),
            DxfError::TooLarge(n) => write!(
                f,
                "The file has {} MB; drawings up to {} MB are read.",
                n / (1024 * 1024),
                MAX_FILE / (1024 * 1024)
            ),
            DxfError::Binary => f.write_str(
                "This is a binary DXF. Save the drawing as an ASCII (text) DXF and import that.",
            ),
            DxfError::Dwg => {
                f.write_str("This is a DWG drawing. Save it as an ASCII DXF and import that.")
            }
            DxfError::NotDxf(why) => write!(f, "This is not a DXF drawing: {why}."),
            DxfError::TooManyLayers => {
                write!(f, "The drawing uses more than {MAX_LAYERS} layers.")
            }
        }
    }
}

impl std::error::Error for DxfError {}

/// The length one unit of the drawing stands for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unit {
    Millimetre,
    Centimetre,
    Metre,
    Micrometre,
    Mil,
    Inch,
    Foot,
}

impl Unit {
    pub const ALL: [Unit; 7] = [
        Unit::Millimetre,
        Unit::Centimetre,
        Unit::Metre,
        Unit::Micrometre,
        Unit::Mil,
        Unit::Inch,
        Unit::Foot,
    ];
    /// The name shown to the user.
    pub fn label(self) -> &'static str {
        match self {
            Unit::Millimetre => "mm",
            Unit::Centimetre => "cm",
            Unit::Metre => "m",
            Unit::Micrometre => "µm",
            Unit::Mil => "mil",
            Unit::Inch => "inch",
            Unit::Foot => "foot",
        }
    }
    /// Millimetres in one unit.
    pub fn in_mm(self) -> f64 {
        match self {
            Unit::Millimetre => 1.0,
            Unit::Centimetre => 10.0,
            Unit::Metre => 1000.0,
            Unit::Micrometre => 0.001,
            Unit::Mil => 0.0254,
            Unit::Inch => 25.4,
            Unit::Foot => 304.8,
        }
    }
    /// The unit of the header variable `$INSUNITS`; `None` = the drawing names none, or one no board is drawn in.
    fn of_insunits(code: i64) -> Option<Unit> {
        match code {
            1 => Some(Unit::Inch),
            2 => Some(Unit::Foot),
            4 => Some(Unit::Millimetre),
            5 => Some(Unit::Centimetre),
            6 => Some(Unit::Metre),
            9 => Some(Unit::Mil),
            13 => Some(Unit::Micrometre),
            _ => None,
        }
    }
}

/// A layer some object of the drawing is on.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DxfLayer {
    pub name: String,
    /// Switched off or frozen in the drawing.
    pub hidden: bool,
    /// Lines, arcs, circles and polylines on it.
    pub lines: usize,
    pub texts: usize,
}

/// One object of the drawing, in drawing units, Y up.
#[derive(Debug, Clone, PartialEq)]
pub struct Entity {
    /// Index into [`Drawing::layers`].
    pub layer: usize,
    pub shape: Shape,
}

/// A corner of a [`Shape::Path`] with the edge that leaves it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Corner {
    pub x: f64,
    pub y: f64,
    /// tan(sweep / 4) of the arc to the next corner, positive = counter-clockwise; 0 = a straight edge.
    pub bulge: f64,
    /// Width of the edge; 0 = the drawing gives none.
    pub width: f64,
}

/// What an [`Entity`] is.
#[derive(Debug, Clone, PartialEq)]
pub enum Shape {
    /// A line or a polyline.
    Path {
        corners: Vec<Corner>,
        closed: bool,
    },
    Circle {
        x: f64,
        y: f64,
        radius: f64,
    },
    /// Counter-clockwise from `start` to `end`, degrees.
    Arc {
        x: f64,
        y: f64,
        radius: f64,
        start: f64,
        end: f64,
    },
    Text(TextItem),
}

/// Where the anchor of a text lies across its width.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Across {
    Left,
    Centre,
    Right,
}

/// Where the anchor of a text lies in its height.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Up {
    /// The base line of the first line.
    Baseline,
    Bottom,
    Middle,
    Top,
}

/// A text of the drawing, one or more lines.
#[derive(Debug, Clone, PartialEq)]
pub struct TextItem {
    pub x: f64,
    pub y: f64,
    /// Height of a capital letter.
    pub height: f64,
    /// Degrees, counter-clockwise.
    pub rotation: f64,
    /// Written backwards (seen in a mirror).
    pub mirrored: bool,
    pub across: Across,
    pub up: Up,
    pub lines: Vec<String>,
    /// From one base line to the next.
    pub line_step: f64,
}

/// A drawing as read.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Drawing {
    /// The unit of the drawing; without [`Drawing::unit_named`] only a guess from its kind (metric or imperial).
    pub unit: Option<Unit>,
    /// The file names its unit.
    pub unit_named: bool,
    /// The layers in use, in the order of their first object.
    pub layers: Vec<DxfLayer>,
    pub entities: Vec<Entity>,
    /// What was not read: kind (plural, as shown to the user) → how many.
    pub left_out: BTreeMap<String, usize>,
    /// What the user should know about the file, one sentence each.
    pub notes: Vec<String>,
}
