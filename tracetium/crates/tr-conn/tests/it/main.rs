//! tr-conn integration tests: one test binary
//! instead of one per file (Q-314, as tr-ui Q-090) – every binary links the crate, and hundreds of them made the
//! Windows test step slow. The test files live in tests/it/; add a new one to tests/it/main.rs, or to
//! tests/timing/main.rs when it has a `timing_*` test (run serially, `--test-threads=1`, Q-304). A test that changes
//! process-wide state (environment variables, global setters) keeps its own file directly in tests/.

mod basic;
mod classes;
mod compare;
mod components;
mod cross;
mod damaged_sizes;
mod directive_rules;
mod erc_matrix;
mod erc_noerc;
mod erc_offgrid;
mod erc_places;
mod erc_unconnected;
mod footprint_update;
mod geometry_and_names;
mod hidden_pins;
mod measured_differences;
mod net_classes_measured;
mod net_names;
mod net_renames;
mod off_sheet;
mod project_levels;
mod protel;
mod repeat;
mod single_pin;
mod sync;
