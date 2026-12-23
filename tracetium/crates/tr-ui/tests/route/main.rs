//! tr-ui integration tests: interactive router and tuning (files route_*.rs).
//!
//! One test binary per group instead of one per file (Q-090): every binary links the whole tr-ui crate, and ~100 of
//! them made the Windows test step exceed its time limit. Add a new test file to the group that fits and list it here.
//! Own binaries on purpose: tests/gpu3d.rs (headless GPU, own CI step), tests/route_budget.rs (timing budget,
//! asserted in release builds – other tests in the same process would load the CPU while it measures) and
//! tests/mentions.rs + tests/mention_open.rs (they set tr_render's process-wide mention names, which every project
//! opened by another test resets).
//! Tests in one binary run in parallel threads of ONE process: a test that changes process-wide state (tr_render's
//! set_mentions / set_project_parameters / set_document_colours, environment variables) needs its own binary.

mod route_autotune;
mod route_drag;
mod route_driver;
mod route_follow;
mod route_gloss;
mod route_inspector;
mod route_leftovers;
mod route_lookahead;
mod route_loops;
mod route_matched;
mod route_modes;
mod route_pair_arcs;
mod route_pair_width;
mod route_q102;
mod route_q122;
mod route_q129;
mod route_q142;
mod route_q178;
mod route_rq129;
mod route_tune_pair;
mod route_tune_target;
