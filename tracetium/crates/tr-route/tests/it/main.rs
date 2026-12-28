//! tr-route integration tests: one test binary
//! instead of one per file (Q-314, as tr-ui Q-090) – every binary links the crate, and hundreds of them made the
//! Windows test step slow. The test files live in tests/it/; add a new one to tests/it/main.rs, or to
//! tests/timing/main.rs when it has a `timing_*` test (run serially, `--test-threads=1`, Q-304). A test that changes
//! process-wide state (environment variables, global setters) keeps its own file directly in tests/.

mod autotune;
mod drag_hug;
mod drag_q129;
mod edit;
mod follow;
mod gloss;
mod gloss_pair_stable;
mod gloss_q102;
mod gloss_q142;
mod hug_rq129;
mod keepout_kinds;
mod keepout_prims;
mod kind_tables;
mod lookahead;
mod loops;
mod model;
mod modes;
mod net_lengths;
mod pair_wave;
mod snap_margin;
mod trim_stacked;
mod tune_clip;
