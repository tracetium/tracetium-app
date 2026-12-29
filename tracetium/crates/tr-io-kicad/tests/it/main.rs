//! tr-io-kicad integration tests: one test binary
//! instead of one per file (Q-314, as tr-ui Q-090) – every binary links the crate, and hundreds of them made the
//! Windows test step slow. The test files live in tests/it/; add a new one to tests/it/main.rs, or to
//! tests/timing/main.rs when it has a `timing_*` test (run serially, `--test-threads=1`, Q-304). A test that changes
//! process-wide state (environment variables, global setters) keeps its own file directly in tests/.

mod blank;
mod board;
mod field_edits;
mod fields;
mod generated_io;
mod import_arcs_vias_pads;
mod lib_footprint;
mod mm_round_trip;
mod netlist;
mod paste;
mod place;
mod placements;
mod project_rule_values_round_trip;
mod range;
mod roundtrip;
mod rule_areas;
mod rules;
mod rules_kinds;
mod rules_write;
mod save;
mod save_board;
mod save_board_gfx;
mod sheet_pins;
mod stackup;
mod sym_file;
mod turn;
