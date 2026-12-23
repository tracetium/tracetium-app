use crate::error::{not_negative, positive, PdnAcError};
use num_complex::Complex64;
use std::f64::consts::TAU;

/// A decoupling capacitor as a series R-L-C branch.
///
/// `c_f` is the capacitance under operating conditions: the caller derates a class 2 ceramic for DC bias, temperature
/// and ageing. `esl_h` is the inductance of the part itself; the connection to the planes is added per placement.
#[derive(Debug, Clone, PartialEq)]
pub struct Capacitor {
    /// Name shown in reports, e.g. "100 nF 0402".
    pub name: String,
    pub c_f: f64,
    pub esr_ohm: f64,
    pub esl_h: f64,
}

impl Capacitor {
    pub(crate) fn check(&self) -> Result<(), PdnAcError> {
        positive("capacitance", self.c_f)?;
        positive("capacitor ESR", self.esr_ohm)?;
        not_negative("capacitor ESL", self.esl_h)?;
        Ok(())
    }

    /// Impedance at `f_hz` with `extra_l_h` of connection inductance in series.
    pub fn impedance(&self, f_hz: f64, extra_l_h: f64) -> Complex64 {
        let w = TAU * f_hz;
        Complex64::new(
            self.esr_ohm,
            w * (self.esl_h + extra_l_h) - 1.0 / (w * self.c_f),
        )
    }

    /// Series resonance 1 / (2π√(LC)) with `extra_l_h` of connection inductance; infinite when both inductances are
    /// zero.
    pub fn resonance_hz(&self, extra_l_h: f64) -> f64 {
        1.0 / (TAU * ((self.esl_h + extra_l_h) * self.c_f).sqrt())
    }
}

/// Parallel resonance of two capacitors: the loop L₁ + L₂ against C₁ and C₂ in series. Exact for the reactances (they
/// cancel in the loop); the maximum of |Z| moves away from it when the ESRs are not small against √(L/C).
pub fn antiresonance_hz(a: (&Capacitor, f64), b: (&Capacitor, f64)) -> f64 {
    let l = a.0.esl_h + a.1 + b.0.esl_h + b.1;
    let c = a.0.c_f * b.0.c_f / (a.0.c_f + b.0.c_f);
    1.0 / (TAU * (l * c).sqrt())
}

/// A voltage regulator as its small-signal output R-L branch.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Regulator {
    pub r_ohm: f64,
    pub l_h: f64,
}

impl Regulator {
    pub(crate) fn check(&self) -> Result<(), PdnAcError> {
        positive("regulator output resistance", self.r_ohm)?;
        not_negative("regulator output inductance", self.l_h)?;
        Ok(())
    }

    /// Impedance at `f_hz`.
    pub fn impedance(&self, f_hz: f64) -> Complex64 {
        Complex64::new(self.r_ohm, TAU * f_hz * self.l_h)
    }
}

/// What the rail has to hold: the impedance must stay below allowed ripple / current step.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TargetImpedance {
    pub supply_v: f64,
    /// Allowed deviation as a fraction of the supply (0.05 = 5 %).
    pub ripple: f64,
    /// Fast current step of the load.
    pub step_a: f64,
}

impl TargetImpedance {
    /// The target in ohms.
    pub fn ohms(&self) -> Result<f64, PdnAcError> {
        positive("supply voltage", self.supply_v)?;
        positive("allowed ripple", self.ripple)?;
        positive("current step", self.step_a)?;
        positive(
            "target impedance",
            self.supply_v * self.ripple / self.step_a,
        )
    }
}
