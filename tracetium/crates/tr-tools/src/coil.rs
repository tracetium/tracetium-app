//! DC inductance of a single-layer, air-core planar spiral.

use std::{error::Error, f64::consts::PI, fmt};

/// Shape of each turn in the spiral.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SpiralShape {
    Square,
    Hexagonal,
    Octagonal,
    Circular,
}

/// The dimensions that determine the inner opening.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Winding {
    /// Opening measured across opposite inner edges, in metres.
    InnerDiameter { inner_diameter_m: f64 },
    /// Uniform trace width and edge-to-edge spacing, in metres.
    Trace { width_m: f64, spacing_m: f64 },
}

/// Geometry of the spiral. Diameters for polygonal spirals are measured across
/// opposite flats. The outer diameter includes the outermost trace.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SpiralCoil {
    pub shape: SpiralShape,
    pub turns: f64,
    pub outer_diameter_m: f64,
    pub winding: Winding,
}

/// An invalid dimension or a result outside the representable range.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CoilError {
    InvalidTurns,
    InvalidOuterDiameter,
    InvalidInnerDiameter,
    InvalidTraceWidth,
    InvalidSpacing,
    WindingDoesNotFit,
    OutOfRange,
}

impl fmt::Display for CoilError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::InvalidTurns => "number of turns must be finite and at least one",
            Self::InvalidOuterDiameter => "outer diameter must be finite and positive",
            Self::InvalidInnerDiameter => {
                "inner diameter must be finite, positive, and smaller than the outer diameter"
            }
            Self::InvalidTraceWidth => "trace width must be finite and positive",
            Self::InvalidSpacing => {
                "spacing must be finite and non-negative, and positive for multiple turns"
            }
            Self::WindingDoesNotFit => {
                "winding must leave a positive opening inside the outer diameter"
            }
            Self::OutOfRange => "coil dimensions or inductance are outside the numerical range",
        })
    }
}

impl Error for CoilError {}

/// Estimates DC inductance in henries using the current-sheet expression
/// (equation 2 and table II of [Simple Accurate Expressions for Planar Spiral
/// Inductances](https://doi.org/10.1109/4.792620)).
///
/// The paper reports typical errors of about 3% versus field solver results and
/// 5% versus measurements on its comparison sets. Accuracy degrades with
/// large spacing-to-width ratios. These figures do not bound error for PCB
/// layouts or account for nearby copper, cores, or high-frequency effects.
///
/// Fractional turns are supported. With width and spacing, the radial build
/// is `turns * width + (turns - 1) * spacing`.
///
/// # Errors
///
/// Returns a [`CoilError`] for invalid dimensions or a non-representable result.
pub fn spiral_inductance_h(coil: SpiralCoil) -> Result<f64, CoilError> {
    let SpiralCoil {
        shape,
        turns,
        outer_diameter_m: outer,
        winding,
    } = coil;
    if !turns.is_finite() || turns < 1.0 {
        return Err(CoilError::InvalidTurns);
    }
    if !outer.is_finite() || outer <= 0.0 {
        return Err(CoilError::InvalidOuterDiameter);
    }

    let span = match winding {
        Winding::InnerDiameter { inner_diameter_m } => {
            if !inner_diameter_m.is_finite() || inner_diameter_m <= 0.0 || inner_diameter_m >= outer
            {
                return Err(CoilError::InvalidInnerDiameter);
            }
            outer - inner_diameter_m
        }
        Winding::Trace { width_m, spacing_m } => {
            if !width_m.is_finite() || width_m <= 0.0 {
                return Err(CoilError::InvalidTraceWidth);
            }
            if !spacing_m.is_finite() || spacing_m < 0.0 || (turns > 1.0 && spacing_m == 0.0) {
                return Err(CoilError::InvalidSpacing);
            }
            let span = 2.0 * (turns * width_m + (turns - 1.0) * spacing_m);
            if span >= outer {
                return Err(CoilError::WindingDoesNotFit);
            }
            span
        }
    };

    let [c1, c2, c3, c4]: [f64; 4] = match shape {
        SpiralShape::Square => [1.27, 2.07, 0.18, 0.13],
        SpiralShape::Hexagonal => [1.09, 2.23, 0.0, 0.17],
        SpiralShape::Octagonal => [1.07, 2.29, 0.0, 0.19],
        SpiralShape::Circular => [1.0, 2.46, 0.0, 0.2],
    };

    let average_diameter = outer - span / 2.0;
    let fill_ratio = (span / average_diameter) / 2.0;
    let factor = c2.ln() - fill_ratio.ln() + fill_ratio * (c3 + c4 * fill_ratio);
    const HALF_MU_0: f64 = 2e-7 * PI;
    let inductance = (HALF_MU_0 * c1 * factor) * average_diameter * turns * turns;
    if !inductance.is_finite() || inductance <= 0.0 {
        return Err(CoilError::OutOfRange);
    }
    Ok(inductance)
}
