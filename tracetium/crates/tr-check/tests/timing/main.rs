//! tr-check integration tests with wall-clock asserts (`timing_*`): one test binary
//! instead of one per file (Q-314, as tr-ui Q-090) – every binary links the crate, and hundreds of them made the
//! Windows test step slow. The test files live in tests/it/; add a new one to tests/it/main.rs, or to
//! tests/timing/main.rs when it has a `timing_*` test (run serially, `--test-threads=1`, Q-304). A test that changes
//! process-wide state (environment variables, global setters) keeps its own file directly in tests/.

#[path = "../common/mod.rs"]
mod common;

#[path = "../it/dfm.rs"]
mod dfm;
#[path = "../it/dfm_fab.rs"]
mod dfm_fab;
#[path = "../it/online_more.rs"]
mod online_more;
#[path = "../it/plane_way_speed.rs"]
mod plane_way_speed;
