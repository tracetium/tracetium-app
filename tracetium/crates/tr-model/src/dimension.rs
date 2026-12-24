//! Dimension objects of a board and what is drawn for them.

use crate::ids::ObjectId;
use crate::layer::Layer;
use crate::pcb::Font;
use crate::units::{Angle, Coord, Point};
use serde::{Deserialize, Serialize};

/// One line RefEDA generates for a dimension object (extension line, dimension line piece, arrow stroke).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DimLine {
    pub start: Point,
    pub end: Point,
    pub width: Coord,
}

/// A dimension object (RefEDA `Dimensions6`) and the lines RefEDA draws for it. The member lines are NOT primitives
/// of the board (no `Tracks6` records): RefEDA rebuilds them from the dimension parameters, so they live here and
/// never reach the track store / writer.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Dimension {
    pub layer: Layer,
    /// RefEDA `DIMENSIONKIND` (1 = linear, see [`Dimension::kind_name`]).
    pub kind: u8,
    pub lines: Vec<DimLine>,
    /// The arcs RefEDA draws for an angular dimension. Old JSON loads as none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub arcs: Vec<DimArc>,
    /// The value text RefEDA generates (prefix + measured value + suffix) with its placement; `None` when the
    /// reader did not generate one. Old JSON loads as `None`.
    #[serde(default)]
    pub text: Option<DimText>,
    /// The texts after the first one: a baseline or datum dimension has one for every measured point.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub more_texts: Vec<DimText>,
    /// The object of every reference, `None` for a free point; empty when no reference has one. Two objects can meet
    /// in the point of a reference, so the point alone does not say which one is measured. Ids are given anew on every
    /// reading, so two readings of a board compare without them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub measured: Vec<Option<ObjectId>>,
}

impl Dimension {
    /// Name of the kind; `None` for a number no kind has.
    pub fn kind_name(&self) -> Option<&'static str> {
        const NAMES: [&str; 10] = [
            "Linear",
            "Angular",
            "Radial",
            "Leader",
            "Datum",
            "Baseline",
            "Center",
            "Standard",
            "Linear Diameter",
            "Radial Diameter",
        ];
        NAMES.get(usize::from(self.kind).checked_sub(1)?).copied()
    }

    /// Every text, the value text first.
    pub fn texts(&self) -> impl Iterator<Item = &DimText> {
        self.text.iter().chain(&self.more_texts)
    }

    /// Where the drawing starts: the first line, else the first arc's centre, else the text.
    pub fn first_point(&self) -> Option<Point> {
        let line = self.lines.first().map(|l| l.start);
        let arc = || self.arcs.first().map(|a| a.center);
        line.or_else(arc)
            .or_else(|| self.text.as_ref().map(|t| t.position))
    }

    /// Moves everything that is drawn by `d`.
    pub fn shift(&mut self, d: Point) {
        for l in &mut self.lines {
            l.start = l.start + d;
            l.end = l.end + d;
        }
        for a in &mut self.arcs {
            a.center = a.center + d;
        }
        for t in self.text.iter_mut().chain(&mut self.more_texts) {
            t.position = t.position + d;
        }
    }
}

/// One arc RefEDA generates for an angular dimension, counter-clockwise from `start_angle` over `sweep` degrees.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct DimArc {
    pub center: Point,
    pub radius: Coord,
    pub start_angle: Angle,
    pub sweep: Angle,
    pub width: Coord,
}

impl DimArc {
    /// The point `along` degrees after the start.
    pub fn at(&self, along: Angle) -> Point {
        let (s, c) = (self.start_angle + along).to_radians().sin_cos();
        let r = self.radius as f64;
        Point::new(
            self.center.x + (r * c).round() as Coord,
            self.center.y + (r * s).round() as Coord,
        )
    }

    /// The arc as straight pieces of at most `step` degrees.
    pub fn points(&self, step: Angle) -> Vec<Point> {
        let n = (self.sweep / step.max(0.1)).ceil().clamp(1.0, 3600.0) as usize;
        (0..=n)
            .map(|k| self.at(self.sweep * k as f64 / n as f64))
            .collect()
    }
}

/// The text RefEDA generates for a dimension object (read-only, like the lines).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DimText {
    /// The displayed string, e.g. `53.00mm` (decimal point `.`).
    pub text: String,
    /// The text location (RefEDA `XLocation` / `YLocation` of the text: the anchor every board text uses).
    pub position: Point,
    pub height: Coord,
    /// Stroke width (stroke font; RefEDA `TEXTLINEWIDTH`).
    pub stroke_width: Coord,
    /// Degrees, counter-clockwise.
    pub rotation: Angle,
    pub font: Font,
}
