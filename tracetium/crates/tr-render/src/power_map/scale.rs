//! Colour scale of the power map (M3, M4): range, colours, labels.

use super::MapKind;
use crate::palette::PDN_SCALE;
use egui::Color32;

/// Range of the scale.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum MapRange {
    /// From the result.
    Auto,
    /// Chosen by the user, in SI units; it stays the same for every result.
    Fixed {
        /// Value of the darkest colour.
        low: f64,
        /// Value of the lightest colour.
        high: f64,
    },
}

impl MapRange {
    /// A fixed range; `None` unless both ends are numbers and `low < high`.
    pub fn fixed(low: f64, high: f64) -> Option<MapRange> {
        (low.is_finite() && high.is_finite() && low < high).then_some(MapRange::Fixed { low, high })
    }
}

/// The colour scale of a map: five labelled steps from dark (low) to light (high).
#[derive(Debug, Clone, PartialEq)]
pub struct Scale {
    /// Value of the darkest colour in SI units.
    pub low: f64,
    /// Value of the lightest colour in SI units; larger values have the same colour.
    pub high: f64,
    /// Heading, e.g. `Current density`.
    pub title: &'static str,
    /// Unit of the labels, e.g. `A/mm²`.
    pub unit: &'static str,
    /// Meaning of the hatch, e.g. `Over 30 A/mm²`; `None` without a limit.
    pub limit_text: Option<String>,
    /// Label units per SI unit.
    factor: f64,
}

/// Number of labelled steps.
pub(super) const STEPS: usize = PDN_SCALE.len();

impl Scale {
    pub(super) fn new(
        kind: MapKind,
        range: MapRange,
        auto: (f64, f64),
        limit: Option<f64>,
        estimate: bool,
    ) -> Scale {
        let (low, high) = match range {
            MapRange::Fixed { low, high } if MapRange::fixed(low, high).is_some() => (low, high),
            MapRange::Fixed { .. } | MapRange::Auto => widen(kind, auto),
        };
        let (title, unit, factor) = match kind {
            MapKind::CurrentDensity => ("Current density", "A/mm²", 1e-6),
            MapKind::Voltage | MapKind::Drop => {
                let title = if kind == MapKind::Drop {
                    "Voltage drop"
                } else {
                    "Voltage"
                };
                let largest = low.abs().max(high.abs());
                if largest >= 1.0 {
                    (title, "V", 1.0)
                } else if largest >= 1e-3 {
                    (title, "mV", 1e3)
                } else {
                    (title, "µV", 1e6)
                }
            }
        };
        let limit_text = limit.map(|l| {
            let text = match kind {
                MapKind::CurrentDensity => format!("Over {} A/mm²", short(l * 1e-6)),
                MapKind::Voltage | MapKind::Drop => format!("Drop over {} %", short(l * 100.0)),
            };
            if estimate {
                format!("{text} (estimate)")
            } else {
                text
            }
        });
        Scale {
            low,
            high,
            title,
            unit,
            limit_text,
            factor,
        }
    }

    /// The colour of a value; values outside the range take the colour of the nearer end.
    pub fn color(&self, value: f64) -> Color32 {
        let t = ((value - self.low) / (self.high - self.low)).clamp(0.0, 1.0);
        let x = t * (STEPS - 1) as f64;
        // t is within 0..=1, so the step index stays inside the table
        let i = (x.floor() as usize).min(STEPS - 2);
        PDN_SCALE[i].lerp_to_gamma(PDN_SCALE[i + 1], (x - i as f64) as f32)
    }

    /// Values of the labelled steps in SI units, low first.
    pub fn steps(&self) -> [f64; STEPS] {
        std::array::from_fn(|i| self.low + (self.high - self.low) * i as f64 / (STEPS - 1) as f64)
    }

    /// The labels of the steps in `unit`, low first, with enough digits to tell them apart.
    pub fn labels(&self) -> [String; STEPS] {
        let step = (self.high - self.low) * self.factor / (STEPS - 1) as f64;
        let digits = (2.0 - step.log10().floor()).clamp(0.0, 9.0) as usize;
        self.steps().map(|v| {
            let s = format!("{:.digits$}", v * self.factor);
            // no "-0.0"
            if s.trim_start_matches(['-', '0', '.']).is_empty() {
                s.trim_start_matches('-').to_string()
            } else {
                s
            }
        })
    }
}

/// A result with one single value still gets a scale with two different ends.
fn widen(kind: MapKind, (low, high): (f64, f64)) -> (f64, f64) {
    // below this difference the values are equal within the solver's tolerance
    let least = match kind {
        MapKind::CurrentDensity => 1.0,
        MapKind::Voltage | MapKind::Drop => 1e-9 * low.abs().max(high.abs()).max(1.0),
    };
    if high - low > least {
        return (low, high);
    }
    match kind {
        MapKind::Voltage => (low - 0.5e-3, high + 0.5e-3),
        MapKind::Drop => (low, high + 1e-3),
        MapKind::CurrentDensity => (low, high + 1e6),
    }
}

/// A limit as the user wrote it: up to three decimals, no trailing zeros.
fn short(v: f64) -> String {
    let s = format!("{v:.3}");
    s.trim_end_matches('0').trim_end_matches('.').to_string()
}

/// A current for a via label.
pub(super) fn amperes(i: f64) -> String {
    if i >= 0.9995 {
        format!("{i:.2} A")
    } else if i >= 0.9995e-3 {
        format!("{:.0} mA", i * 1e3)
    } else {
        format!("{:.0} µA", i * 1e6)
    }
}
