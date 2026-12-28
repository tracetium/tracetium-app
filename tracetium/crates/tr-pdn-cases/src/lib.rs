//! Reference cases of the power delivery network (PDN) analysis.
//!
//! Each case is a JSON file in `cases/`: geometry and devices, the expected values with their tolerance, the
//! derivation, sources and limits of validity. The values come from closed forms and are checked by a second method in
//! `tools/pdn_cases.py`, which shares no code with a solver.
//!
//! `tests/it/dc_solver.rs` and `tests/it/ac_network.rs` run the solvers on every case of [`all`]: DC cases become a [`tr_pdn::DcProblem`] with [`DcModel::problem`], the
//! answer goes to [`compare_dc`] (values) or [`compare_error`] (cases that must fail). AC cases give their inputs and
//! values as data; [`Expected::deviation`] judges one value.
//!
//! [`sample_board`] builds the board of one of these cases for tests that start from a board.

#![forbid(unsafe_code)]

mod board;
mod case;
mod compare;
mod problem;
mod shape;

pub use board::{sample_board, SAMPLE_CASE};
pub use case::*;
pub use compare::{compare_dc, compare_error, Deviation};
pub use shape::{Shape, ARC_CORNERS};

macro_rules! case_files {
    ($($id:literal),* $(,)?) => {
        /// (id, JSON text) of every case, in the order of the ids.
        pub const CASE_FILES: &[(&str, &str)] =
            &[$(($id, include_str!(concat!("../cases/", $id, ".json")))),*];
    };
}

case_files![
    "ac-antiresonance",
    "ac-capacitor",
    "ac-mounted-capacitor",
    "ac-planes-capacitance",
    "ac-planes-transfer",
    "ac-regulator-capacitor",
    "ac-target",
    "ac-ten-capacitors",
    "ac-via-pair",
    "dc-annulus",
    "dc-arc-90",
    "dc-barrel-coaxial",
    "dc-barrel-not-joined",
    "dc-barrel-polygon-hole",
    "dc-bus-5-loads",
    "dc-corner",
    "dc-ideal-source",
    "dc-isolated-regulator",
    "dc-limit-behind-series",
    "dc-limit-behind-series-met",
    "dc-limit-ground",
    "dc-limit-ground-met",
    "dc-limit-negative-rail",
    "dc-limit-negative-source",
    "dc-limit-remote-ground",
    "dc-limit-stacked-sources",
    "dc-limit-two-regulators",
    "dc-plate-4-corners",
    "dc-regulator-10ma",
    "dc-regulator-1a",
    "dc-regulator-chain",
    "dc-sample-board",
    "dc-series-element",
    "dc-slot-hole",
    "dc-small-load",
    "dc-small-load-1ma",
    "dc-strip",
    "dc-strip-hot",
    "dc-supply-loop",
    "dc-unconnected-pad",
    "dc-via-row",
    "dc-via-row-polygon-holes",
    "dc-via-through-cutout",
    "dc-width-step",
    "err-barrel-in-loop",
    "err-no-return",
    "err-no-thickness",
    "err-pin-without-pad",
    "err-split-copper",
];

/// Every reference case, in the order of [`CASE_FILES`].
pub fn all() -> Result<Vec<Case>, serde_json::Error> {
    CASE_FILES
        .iter()
        .map(|(_, text)| serde_json::from_str(text))
        .collect()
}
