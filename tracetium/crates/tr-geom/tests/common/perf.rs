//! Timing budgets of the tr-geom tests and the slack factor of the machine (D-094).
//!
//! The limits stay the same everywhere. Only a machine that names a factor in the environment variable
//! `TR_PERF_SLACK` gets them multiplied by it: the self-hosted build machines of the desktop workflow, which compile
//! and test other runners' work at the same time, set `2` (desktop run 46822245297, linux-wsl: plane necks per
//! moved via median 51.8 ms against the 50 ms budget; re-pour per move at 4x 18.8 ms against the 15 ms noise floor).
//! The factor is limited to 1–4 so that a typo cannot switch a budget off; anything unreadable counts as 1 – the
//! same rule as `tr_3d::perf`. The tr-route, tr-mcp tests use this file too (`#[path]`, Q-304), so each
//! test binary uses only some of the helpers.

use std::time::Duration;

fn factor() -> f64 {
    std::env::var("TR_PERF_SLACK")
        .ok()
        .and_then(|v| v.trim().parse::<f64>().ok())
        .filter(|f| f.is_finite())
        .map_or(1.0, |f| f.clamp(1.0, 4.0))
}

/// `limit` multiplied by the factor of this machine (1 unless `TR_PERF_SLACK` is set).
#[allow(dead_code)]
pub fn budget(limit: Duration) -> Duration {
    limit.mul_f64(factor())
}

/// A limit in any unit (ms, µs, s) multiplied by the same factor.
#[allow(dead_code)]
pub fn slacked(limit: f64) -> f64 {
    limit * factor()
}
