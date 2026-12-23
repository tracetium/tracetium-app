//! tr-route integration tests with wall-clock asserts (`timing_*`): one test binary
//! instead of one per file (Q-314, as tr-ui Q-090) – every binary links the crate, and hundreds of them made the
//! Windows test step slow. The test files live in tests/it/; add a new one to tests/it/main.rs, or to
//! tests/timing/main.rs when it has a `timing_*` test (run serially, `--test-threads=1`, Q-304). A test that changes
//! process-wide state (environment variables, global setters) keeps its own file directly in tests/.

#[path = "../common/mod.rs"]
mod common;
#[allow(dead_code)]
#[path = "../../../tr-geom/tests/common/perf.rs"]
mod perf;

#[path = "../it/clock.rs"]
mod clock;
#[path = "../it/convex.rs"]
mod convex;
#[path = "../it/diffpair.rs"]
mod diffpair;
#[path = "../it/diffpair_shove.rs"]
mod diffpair_shove;
#[path = "../it/drag.rs"]
mod drag;
#[path = "../it/frame.rs"]
mod frame;
#[path = "../it/incremental.rs"]
mod incremental;
#[path = "../it/oracle.rs"]
mod oracle;
#[path = "../it/pair_arcs.rs"]
mod pair_arcs;
#[path = "../it/robust.rs"]
mod robust;
#[path = "../it/search_pause.rs"]
mod search_pause;
#[path = "../it/separation.rs"]
mod separation;
#[path = "../it/shove.rs"]
mod shove;
#[path = "../it/tune.rs"]
mod tune;
#[path = "../it/walkaround.rs"]
mod walkaround;
#[path = "../it/walkaround_shove_properties.rs"]
mod walkaround_shove_properties;
#[path = "../it/world.rs"]
mod world;
