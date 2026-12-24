use std::fmt;

use tr_pdn::PdnError;

/// Why no impedance input could be read from the board.
#[derive(Debug, Clone, PartialEq)]
pub enum AcExtractError {
    /// The copper of a net or the stack-up cannot be used.
    Copper(PdnError),
    /// Supply and return are the same net.
    SameNet,
    /// No copper of the supply net faces copper of the return net, so there is no plane pair.
    NoFacingCopper { supply: String, ret: String },
    /// A value stated by the caller is out of range.
    InvalidInput { what: String, value: f64 },
    /// A component named by the caller is not on the board.
    UnknownComponent { id: u64 },
    /// The input is not complete enough for an impedance calculation.
    Incomplete { what: String },
}

impl fmt::Display for AcExtractError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Copper(e) => e.fmt(f),
            Self::SameNet => write!(f, "supply and return are the same net"),
            Self::NoFacingCopper { supply, ret } => write!(
                f,
                "no copper of {supply} faces copper of {ret}: there is no plane pair"
            ),
            Self::InvalidInput { what, value } => write!(f, "{what} cannot be {value}"),
            Self::UnknownComponent { id } => write!(f, "component {id} is not on the board"),
            Self::Incomplete { what } => write!(f, "{what} is missing"),
        }
    }
}

impl std::error::Error for AcExtractError {}

impl From<PdnError> for AcExtractError {
    fn from(e: PdnError) -> Self {
        Self::Copper(e)
    }
}
