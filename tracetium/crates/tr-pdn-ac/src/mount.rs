use crate::error::{not_negative, positive, PdnAcError};
use crate::MU_0;
use std::f64::consts::{PI, TAU};

/// Loop inductance of two parallel vias carrying opposite currents (two-wire line, external inductance):
/// μ₀·h/π · arcosh(s / 2r). `spacing_m` is centre to centre.
pub fn via_pair_inductance(
    length_m: f64,
    diameter_m: f64,
    spacing_m: f64,
) -> Result<f64, PdnAcError> {
    not_negative("via length", length_m)?;
    positive("via diameter", diameter_m)?;
    positive("via spacing", spacing_m)?;
    if spacing_m <= diameter_m {
        return Err(PdnAcError::ViasOverlap {
            spacing_m,
            diameter_m,
        });
    }
    Ok(MU_0 * length_m / PI * (spacing_m / diameter_m).acosh())
}

/// Inductance per metre of a trace of width `width_m` at height `height_m` over a plane: L' = μ₀/2π · ln(F·h/w +
/// √(1 + (2h/w)²)), the air-filled microstrip of Hammerstad and Jensen (Z₀₁ = c·L').
pub fn microstrip_inductance_per_m(width_m: f64, height_m: f64) -> Result<f64, PdnAcError> {
    positive("trace width", width_m)?;
    positive("height over the plane", height_m)?;
    let hw = height_m / width_m;
    let f = 6.0 + (TAU - 6.0) * (-(30.666 * hw).powf(0.7528)).exp();
    Ok(MU_0 / TAU * (f * hw + (1.0 + 4.0 * hw * hw).sqrt()).ln())
}

/// How a capacitor is connected: one supply and one ground via down to the nearest plane of the pair, and the traces
/// between pads and vias. The path through the plane pair itself belongs to [`crate::PlanePair`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Mount {
    /// Component side copper to the nearest plane of the pair.
    pub depth_m: f64,
    /// Outer diameter of the via barrel (drill).
    pub via_diameter_m: f64,
    /// Supply via to ground via, centre to centre.
    pub via_spacing_m: f64,
    /// Total trace length of both sides; zero for vias in the pads.
    pub trace_length_m: f64,
    pub trace_width_m: f64,
}

impl Mount {
    /// Connection inductance, without the part's own ESL.
    pub fn inductance_h(&self) -> Result<f64, PdnAcError> {
        positive("depth of the plane", self.depth_m)?;
        not_negative("trace length", self.trace_length_m)?;
        let vias = via_pair_inductance(self.depth_m, self.via_diameter_m, self.via_spacing_m)?;
        let trace = if self.trace_length_m > 0.0 {
            self.trace_length_m * microstrip_inductance_per_m(self.trace_width_m, self.depth_m)?
        } else {
            0.0
        };
        Ok(vias + trace)
    }
}
