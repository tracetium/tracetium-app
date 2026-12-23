//! Optional phase profiler (cargo feature `prof`; without it every call compiles to nothing).
//! Per-thread accumulators of wall time per named phase – a profiling aid for the timed tests
//! (`TR_ROUTE_SLOW_MS`), never used for results (determinism is unaffected).

#[cfg(feature = "prof")]
mod imp {
    use std::cell::RefCell;
    use std::time::Instant;

    thread_local! {
        static ACC: RefCell<Vec<(&'static str, f64, u32)>> = const { RefCell::new(Vec::new()) };
    }

    pub struct Scope(&'static str, Instant);

    impl Drop for Scope {
        fn drop(&mut self) {
            let ms = self.1.elapsed().as_secs_f64() * 1e3;
            ACC.with(|a| {
                let mut a = a.borrow_mut();
                match a.iter_mut().find(|e| e.0 == self.0) {
                    Some(e) => {
                        e.1 += ms;
                        e.2 += 1;
                    }
                    None => a.push((self.0, ms, 1)),
                }
            });
        }
    }

    pub fn scope(name: &'static str) -> Scope {
        Scope(name, Instant::now())
    }

    /// Add a count (reported in the time column) to `name`.
    pub fn count(name: &'static str, n: f64) {
        ACC.with(|a| {
            let mut a = a.borrow_mut();
            match a.iter_mut().find(|e| e.0 == name) {
                Some(e) => {
                    e.1 += n;
                    e.2 += 1;
                }
                None => a.push((name, n, 1)),
            }
        });
    }

    /// Accumulated (phase, ms, calls) since the last take, in first-seen order; resets.
    pub fn take() -> Vec<(&'static str, f64, u32)> {
        ACC.with(|a| std::mem::take(&mut *a.borrow_mut()))
    }
}

#[cfg(not(feature = "prof"))]
mod imp {
    pub struct Scope;
    /// (empty: lets a scope be ended early with `drop`, as with the feature)
    impl Drop for Scope {
        #[inline(always)]
        fn drop(&mut self) {}
    }
    #[inline(always)]
    pub fn scope(_: &'static str) -> Scope {
        Scope
    }
    #[inline(always)]
    pub fn count(_: &'static str, _: f64) {}
    pub fn take() -> Vec<(&'static str, f64, u32)> {
        Vec::new()
    }
}

pub use imp::{count, scope, take, Scope};
