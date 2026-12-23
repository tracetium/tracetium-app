//! The max-frame gate clock (tests/common): thread CPU time, never above wall-clock time, and
//! not inflated by sleeping (a stand-in for being descheduled under load).

use crate::common;

#[test]
fn timing_gate_clock_counts_work_not_waiting() {
    let c = common::FrameClock::start();
    let mut x = 1u64;
    let t = std::time::Instant::now();
    while t.elapsed().as_millis() < 20 {
        x = x.wrapping_mul(6364136223846793005).wrapping_add(1);
    }
    std::hint::black_box(x);
    let busy = c.gate_ms();
    assert!(busy > 5.0 && busy <= c.wall_ms() + 1e-9, "busy {busy}");
    let (_, slept) =
        common::gate_timed(|| std::thread::sleep(std::time::Duration::from_millis(30)));
    if cfg!(target_os = "linux") {
        assert!(slept < 10.0, "sleep counted {slept} ms");
    } else {
        assert!(slept >= 25.0);
    }
}
