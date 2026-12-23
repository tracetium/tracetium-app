//! tr-geom integration tests with wall-clock asserts (`timing_*`): one test binary
//! instead of one per file (Q-314, as tr-ui Q-090) – every binary links the crate, and hundreds of them made the
//! Windows test step slow. The test files live in tests/it/; add a new one to tests/it/main.rs, or to
//! tests/timing/main.rs when it has a `timing_*` test (run serially, `--test-threads=1`, Q-304). A test that changes
//! process-wide state (environment variables, global setters) keeps its own file directly in tests/.

#[path = "../common/blocks.rs"]
mod blocks;
#[path = "../common/opening.rs"]
mod opening;
#[allow(dead_code)]
#[path = "../common/perf.rs"]
mod perf;

#[path = "../it/budgets.rs"]
mod budgets;
#[path = "../it/online_check.rs"]
mod online_check;
#[path = "../it/online_conn.rs"]
mod online_conn;
#[path = "../it/plane.rs"]
mod plane;
#[path = "../it/ratsnest_budget.rs"]
mod ratsnest_budget;
#[path = "../it/routed.rs"]
mod routed;
#[path = "../it/scaling.rs"]
mod scaling;
#[path = "../it/unused.rs"]
mod unused;
