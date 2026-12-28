//! Power delivery network (PDN) analysis.
//!
//! This crate owns the shared data contract of the PDN work (spec `docs/features/R15-pdn.md` §4 in the maintainers'
//! folder): the copper of a net as seen by a solver ([`NetCopper`]), the devices that drive or load it ([`Device`]),
//! the DC problem ([`DcProblem`]), its result ([`DcResult`]) and the typed errors ([`PdnError`]).
//!
//! Rules of the contract:
//! - SI units in `f64` everywhere (m, V, A, Ω, S/m, °C for temperature). Conversion from model units happens only
//!   in the extractor crate.
//! - Y axis up, copper layer index 0 = top copper.
//! - A net is identified by an opaque [`NetKey`] chosen by the extractor, never by its name alone.
//! - The contract only grows: fields and variants are added, never renamed or removed.
//! - Serialisation (serde) is deterministic: the same value always gives the same bytes.

#![forbid(unsafe_code)]

mod cancel;
mod contract;
mod error;
mod mesh;
mod solve;
mod sparse;
mod validate;

pub use cancel::CancelToken;
pub use contract::*;
pub use error::PdnError;
pub use solve::{solve_dc, solve_dc_cancellable};
