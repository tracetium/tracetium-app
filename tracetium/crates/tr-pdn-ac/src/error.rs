use std::fmt;

/// Why an analysis or a design could not run. Every variant names the value to correct.
#[derive(Debug, Clone, PartialEq)]
pub enum PdnAcError {
    /// The quantity must be a finite number greater than zero.
    NotPositive { what: &'static str, value: f64 },
    /// The quantity must be a finite number, zero or more.
    Negative { what: &'static str, value: f64 },
    /// A port (via) does not lie completely on the plane pair.
    PortOffPlane { x_m: f64, y_m: f64 },
    /// The two vias of a mount touch or overlap.
    ViasOverlap { spacing_m: f64, diameter_m: f64 },
    /// The upper frequency must be above the lower one.
    EmptyRange { f_min_hz: f64, f_max_hz: f64 },
    /// A lumped network without capacitance, regulator and capacitor has no finite impedance.
    NothingConnected,
    /// The capacitor design got no part or no site to choose from.
    NothingToChoose { what: &'static str },
    /// The problem is larger than the crate accepts.
    TooLarge {
        what: &'static str,
        count: usize,
        max: usize,
    },
}

impl fmt::Display for PdnAcError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            PdnAcError::NotPositive { what, value } => {
                write!(f, "{what} must be greater than zero, got {value}")
            }
            PdnAcError::Negative { what, value } => {
                write!(f, "{what} must be zero or more, got {value}")
            }
            PdnAcError::PortOffPlane { x_m, y_m } => write!(
                f,
                "the via at ({x_m} m, {y_m} m) does not lie completely on the plane pair"
            ),
            PdnAcError::ViasOverlap {
                spacing_m,
                diameter_m,
            } => write!(
                f,
                "via spacing {spacing_m} m must be larger than the via diameter {diameter_m} m"
            ),
            PdnAcError::EmptyRange { f_min_hz, f_max_hz } => write!(
                f,
                "the frequency range {f_min_hz} Hz to {f_max_hz} Hz is empty"
            ),
            PdnAcError::NothingConnected => write!(
                f,
                "nothing is connected to the rail: no plane capacitance, regulator or capacitor"
            ),
            PdnAcError::NothingToChoose { what } => {
                write!(f, "the capacitor design needs at least one {what}")
            }
            PdnAcError::TooLarge { what, count, max } => {
                write!(f, "too many {what}: {count}, at most {max} are supported")
            }
        }
    }
}

impl std::error::Error for PdnAcError {}

pub(crate) fn positive(what: &'static str, value: f64) -> Result<f64, PdnAcError> {
    if value.is_finite() && value > 0.0 {
        Ok(value)
    } else {
        Err(PdnAcError::NotPositive { what, value })
    }
}

pub(crate) fn not_negative(what: &'static str, value: f64) -> Result<f64, PdnAcError> {
    if value.is_finite() && value >= 0.0 {
        Ok(value)
    } else {
        Err(PdnAcError::Negative { what, value })
    }
}
