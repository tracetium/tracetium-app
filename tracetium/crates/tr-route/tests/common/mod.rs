//! Shared test support: a frame clock for max-frame assertions.
//!
//! The max-frame gates (one slow frame fails the test) measured wall-clock time and could
//! flake when the parallel test run shares the cores (run 82: one unreproduced failure). They
//! now measure the calling thread's CPU time, which a busy neighbour thread does not inflate;
//! on an idle machine it equals the wall-clock time of the (single-threaded) router code.
//! p95 budgets keep measuring wall-clock time.
#![allow(dead_code)]

use std::time::Instant;

#[cfg(target_os = "linux")]
mod sys {
    #[repr(C)]
    struct Timespec {
        tv_sec: i64,
        tv_nsec: i64,
    }
    extern "C" {
        fn clock_gettime(clk: i32, ts: *mut Timespec) -> i32;
    }
    const CLOCK_THREAD_CPUTIME_ID: i32 = 3;

    /// CPU time of the calling thread in ns, `None` if the clock is unavailable.
    #[allow(unsafe_code)] // G6: clock_gettime for the thread CPU clock
    pub fn thread_cpu_ns() -> Option<i128> {
        let mut ts = Timespec {
            tv_sec: 0,
            tv_nsec: 0,
        };
        // SAFETY: `ts` is a valid, writable timespec (64-bit Linux layout).
        let rc = unsafe { clock_gettime(CLOCK_THREAD_CPUTIME_ID, &mut ts) };
        (rc == 0).then(|| ts.tv_sec as i128 * 1_000_000_000 + ts.tv_nsec as i128)
    }
}

#[cfg(not(target_os = "linux"))]
mod sys {
    pub fn thread_cpu_ns() -> Option<i128> {
        None
    }
}

/// Wall-clock and thread-CPU stopwatch.
pub struct FrameClock {
    wall: Instant,
    cpu: Option<i128>,
}

impl FrameClock {
    pub fn start() -> Self {
        FrameClock {
            cpu: sys::thread_cpu_ns(),
            wall: Instant::now(),
        }
    }

    /// Wall-clock ms since start.
    pub fn wall_ms(&self) -> f64 {
        self.wall.elapsed().as_secs_f64() * 1e3
    }

    /// The time a max-frame gate checks: thread CPU ms since start (wall-clock where the
    /// thread clock is unavailable), never more than the wall-clock time.
    pub fn gate_ms(&self) -> f64 {
        let wall = self.wall_ms();
        match (self.cpu, sys::thread_cpu_ns()) {
            (Some(a), Some(b)) => ((b - a) as f64 / 1e6).min(wall),
            _ => wall,
        }
    }
}

/// Runs `f`, returning its result and the gate time in ms.
pub fn gate_timed<R>(f: impl FnOnce() -> R) -> (R, f64) {
    let c = FrameClock::start();
    let r = f();
    (r, c.gate_ms())
}

/// Seeds of a seeded test loop: `TR_ROUTE_FUZZ_FIRST` (default 0) .. `TR_ROUTE_FUZZ_SEEDS`
/// (default `default`) – for long robustness sweeps and replaying one failing seed (run 89).
pub fn fuzz_range(default: u64) -> std::ops::Range<u64> {
    let var = |k: &str, d: u64| {
        std::env::var(k)
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(d)
    };
    var("TR_ROUTE_FUZZ_FIRST", 0)..var("TR_ROUTE_FUZZ_SEEDS", default)
}
