//! tr-3d integration tests: one test binary
//! instead of one per file (Q-314, as tr-ui Q-090) – every binary links the crate, and hundreds of them made the
//! Windows test step slow. The test files live in tests/it/; add a new one to tests/it/main.rs, or to
//! tests/timing/main.rs when it has a `timing_*` test (run serially, `--test-threads=1`, Q-304). A test that changes
//! process-wide state (environment variables, global setters) or asserts on the process's peak memory (VmHWM: stream.rs,
//! scene_budget.rs – in a shared binary the peak of an earlier test counts, desktop run 48850617107) keeps its own file
//! directly in tests/.

mod angles;
mod cbs;
mod freecad_blackbox;
mod from_model;
mod models;
mod occ_blackbox;
mod refeda_roundtrip;
mod subface;
mod tess;
mod units;
mod variants;
