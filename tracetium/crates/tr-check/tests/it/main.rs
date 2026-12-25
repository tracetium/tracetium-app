//! tr-check integration tests: one test binary
//! instead of one per file (Q-314, as tr-ui Q-090) – every binary links the crate, and hundreds of them made the
//! Windows test step slow. The test files live in tests/it/; add a new one to tests/it/main.rs, or to
//! tests/timing/main.rs when it has a `timing_*` test (run serially, `--test-threads=1`, Q-304). A test that changes
//! process-wide state (environment variables, global setters) keeps its own file directly in tests/.

#[path = "../common/mod.rs"]
mod common;

mod batch;
mod board_edge_kinds;
mod board_edge_regions;
mod body_side;
mod clearance_matrix;
mod copper_options;
mod copper_texts;
mod damaged_values;
mod dfm_sliver_raster;
mod drc_correctness;
mod fab_robust;
mod fab_view_data;
mod library;
mod mask_from_hole;
mod more;
mod notch_reference;
mod online;
mod pad_copper_shift;
mod pad_options;
mod padexit;
mod past_outline;
mod report;
mod rule_limit_rounding;
mod rule_limit_saved;
mod rule_scope_reference;
mod ruleset;
mod shared_geometry;
mod spacing_reference;
mod surface;
mod violation_message_precision;
