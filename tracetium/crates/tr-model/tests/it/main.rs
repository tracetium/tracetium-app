//! tr-model integration tests: one test binary
//! instead of one per file (Q-314, as tr-ui Q-090) – every binary links the crate, and hundreds of them made the
//! Windows test step slow. The test files live in tests/it/; add a new one to tests/it/main.rs, or to
//! tests/timing/main.rs when it has a `timing_*` test (run serially, `--test-threads=1`, Q-304). A test that changes
//! process-wide state (environment variables, global setters) keeps its own file directly in tests/.

mod assembly;
mod assembly_check;
mod assembly_harness;
mod assembly_link;
mod assembly_mate;
mod assembly_part;
mod assembly_part_connector;
mod assembly_view;
mod bounds;
mod harness;
mod harness_lib;
mod harness_lookup;
mod harness_starter;
mod model;
mod query;
mod robust_text_readers;
mod rule_lengths;
mod rule_record;
mod rule_tenting;
mod tuning;
