//! Typed errors of the PDN analysis. No code path of this crate panics on user data.

use std::fmt;

use crate::{DeviceId, LayerIndex, NetKey, PinRef};

/// Why a PDN problem cannot be solved.
#[derive(Debug, Clone, PartialEq)]
pub enum PdnError {
    /// A value is out of its allowed range (non-finite, negative thickness, empty polygon, …).
    InvalidInput {
        /// Where the bad value is, e.g. `layers[1].thickness_m`.
        field: String,
        /// What is wrong with it.
        reason: String,
    },
    /// Data the computation needs is missing (e.g. a device pin without a pad on its net).
    MissingData {
        /// What is missing.
        what: String,
    },
    /// A layer index does not exist in the stack-up.
    UnknownLayer {
        /// Where the index is used.
        field: String,
        /// The index.
        layer: LayerIndex,
    },
    /// A device refers to a net that is not part of the problem.
    UnknownNet {
        /// The device.
        device: DeviceId,
        /// The net key.
        net: NetKey,
    },
    /// Two items share an identifier that must be unique.
    DuplicateId {
        /// Kind of item, e.g. `device` or `net`.
        kind: &'static str,
        /// The identifier.
        id: String,
    },
    /// Terminals of a net that must exchange current are not joined by copper.
    Disconnected {
        /// The net.
        net: NetKey,
        /// Pins that lie on separate copper islands.
        pins: Vec<PinRef>,
    },
    /// Current drawn by a device has no path back to a source.
    NoReturnPath {
        /// The device.
        device: DeviceId,
    },
    /// Paths of series parts with different `v_drop`s give a net more distinct reference voltages of one supply than the role
    /// search keeps (each can decide a verdict, so none is dropped): the circuit is too complex to judge against the
    /// given drop limit (without a limit the net is left unjudged and named instead).
    TooManyReferences {
        /// The net.
        net: NetKey,
        /// Distinct references when the search stopped.
        count: usize,
    },
    /// The iterative solver did not reach its tolerance.
    NotConverged {
        /// Iterations done.
        iterations: usize,
        /// Relative residual reached.
        residual: f64,
    },
    /// The caller cancelled the computation ([`crate::CancelToken::cancel`]) before it finished.
    Cancelled,
}

impl fmt::Display for PdnError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidInput { field, reason } => write!(f, "invalid value in {field}: {reason}"),
            Self::MissingData { what } => write!(f, "missing data: {what}"),
            Self::UnknownLayer { field, layer } => {
                write!(
                    f,
                    "{field} refers to copper layer {} which does not exist",
                    layer.0
                )
            }
            Self::UnknownNet { device, net } => {
                write!(
                    f,
                    "device {} refers to net {} which is not in the analysis",
                    device.0, net.0
                )
            }
            Self::DuplicateId { kind, id } => write!(f, "{kind} id {id} is used more than once"),
            Self::Disconnected { net, pins } => {
                let list: Vec<String> = pins
                    .iter()
                    .map(|p| format!("{}.{}", p.component, p.pin))
                    .collect();
                write!(
                    f,
                    "net {}: pins {} are not joined by copper",
                    net.0,
                    list.join(", ")
                )
            }
            Self::NoReturnPath { device } => {
                write!(f, "device {} has no return path to a source", device.0)
            }
            Self::TooManyReferences { net, count } => write!(
                f,
                "net {} is reached by paths of series parts with more than {} different voltage drops; the circuit is \
                 too complex to judge its rails",
                net.0,
                count - 1
            ),
            Self::NotConverged {
                iterations,
                residual,
            } => write!(
                f,
                "solver did not converge after {iterations} iterations (residual {residual:e})"
            ),
            Self::Cancelled => write!(f, "the computation was cancelled"),
        }
    }
}

impl std::error::Error for PdnError {}
