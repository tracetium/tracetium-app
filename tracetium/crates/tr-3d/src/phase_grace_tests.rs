//! The grace of an essential meshing phase on the nominal clock ([`PhaseGrace`]).
use super::*;
use crate::uvfix::budget;
use std::time::Duration;

/// Whether a phase of `work` nominal time is given up when the budget is spent and `idle` real time, which the
/// nominal clock does not count, passed between the start of that clock and the phase. On a thread of its own: the
/// first phase of a thread is the case that went wrong.
fn given_up(idle: Duration, work: Duration) -> bool {
    std::thread::spawn(move || {
        let _clock = budget::nominal_clock(100_000);
        let _budget = budget::set(budget::after(Some(Duration::from_millis(1))));
        budget::spend(1_000_001);
        std::thread::sleep(idle);
        let phase = PhaseGrace::start();
        budget::spend(work.as_nanos() as u64);
        phase.give_up()
    })
    .join()
    .unwrap()
}

#[test]
fn a_phase_gets_its_grace_of_counted_work_and_no_more() {
    let ms = Duration::from_millis;
    for idle in [ms(0), ms(200)] {
        assert!(!given_up(idle, PHASE_GRACE), "within the grace, {idle:?}");
        assert!(given_up(idle, PHASE_GRACE + ms(1)), "past it, {idle:?}");
    }
}
