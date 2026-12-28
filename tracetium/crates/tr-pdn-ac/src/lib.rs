//! AC part of the power distribution network analysis (R15, PDN-4): the impedance Z(f) of a supply rail seen from one
//! point of the board, the target impedance it is compared with, and a decoupling capacitor proposal with reasons.
//!
//! - [`Pdn`] = plane pair (or a lumped node) + regulators + placed capacitors; [`Pdn::impedance`] is Z at one
//!   frequency, [`Pdn::sweep`] a logarithmic sweep with every resonance located between the grid points.
//! - [`TargetImpedance`] = allowed ripple / current step.
//! - [`design`] picks parts and sites from the lists of the caller until the target is met, and says why.
//! - [`RELATIONS`] lists every physical relation used here with its source and range of validity.
//!
//! All quantities are SI (`f64`: m, H, F, Ω, Hz). The time convention is e^{jωt}. Nothing is read from a board or a
//! file and no value is defaulted: a missing value is the caller's to report. Regions the relations do not cover come
//! back as [`Caution`]s of the sweep.
//!
//! Not covered: planes that are not rectangular, cut-outs, more than one plane pair, frequency-dependent permittivity,
//! ESR and ESL, package and die.

mod design;
mod error;
mod mount;
mod network;
mod parts;
mod plane;
mod relations;

pub use design::{
    design, design_unless, Design, DesignInput, Removal, Site, Step, MAX_ADDED, MIN_PER_DECADE,
};
pub use error::PdnAcError;
pub use mount::{microstrip_inductance_per_m, via_pair_inductance, Mount};
pub use network::{
    Caution, Extremum, Pdn, PlacedCapacitor, PlacedRegulator, Spreading, Sweep, SweepRange, ZPoint,
    MAX_POINTS, MAX_PORTS,
};
pub use num_complex::Complex64;
pub use parts::{antiresonance_hz, Capacitor, Regulator, TargetImpedance};
pub use plane::{PlanePair, Port};
pub use relations::{Relation, RELATIONS};

/// Vacuum permeability (H/m), CODATA 2018.
pub const MU_0: f64 = 1.256_637_062_12e-6;
/// Vacuum permittivity (F/m), CODATA 2018.
pub const EPS_0: f64 = 8.854_187_812_8e-12;
