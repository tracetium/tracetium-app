//! Wall-clock budgets of the timing tests (Q-196, N-066, owner D-094 point 4).
//!
//! The timing tests keep their limits everywhere. Only a machine that names a factor in the environment variable
//! `TR_PERF_SLACK` gets them multiplied by it: the self-hosted Windows build machine of the desktop workflow, which
//! compiles and tests other runners' work at the same time, sets `2` (desktop run 44568745802: board mesh with 2000
//! holes 163.0 ms against the 150 ms budget; 113.7 ms in the 2-core Linux container of the main runner). The factor is
//! limited to 1–4 so that a typo cannot switch a budget off; anything unreadable counts as 1.

use std::time::Duration;

/// Name of the environment variable with the factor.
pub const SLACK_VAR: &str = "TR_PERF_SLACK";

/// The factor from a value of [`SLACK_VAR`]: a number 1–4 (clamped), otherwise 1.
pub fn slack_of(value: Option<&str>) -> f64 {
    value
        .and_then(|v| v.trim().parse::<f64>().ok())
        .filter(|f| f.is_finite())
        .map_or(1.0, |f| f.clamp(1.0, 4.0))
}

/// The factor of this machine (1 unless [`SLACK_VAR`] is set).
pub fn slack() -> f64 {
    slack_of(std::env::var(SLACK_VAR).ok().as_deref())
}

/// A budget in milliseconds on this machine.
pub fn budget_ms(ms: f64) -> f64 {
    ms * slack()
}

/// A budget as a duration on this machine.
pub fn budget(d: Duration) -> Duration {
    d.mul_f64(slack())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_factor_is_one_unless_a_number_from_one_to_four_is_named() {
        assert_eq!(slack_of(None), 1.0);
        assert_eq!(slack_of(Some("")), 1.0);
        assert_eq!(slack_of(Some("fast")), 1.0);
        assert_eq!(slack_of(Some("NaN")), 1.0);
        assert_eq!(slack_of(Some("inf")), 1.0);
        assert_eq!(slack_of(Some("2")), 2.0);
        assert_eq!(slack_of(Some(" 1.5 ")), 1.5);
        assert_eq!(slack_of(Some("0.5")), 1.0);
        assert_eq!(slack_of(Some("100")), 4.0);
    }
}
