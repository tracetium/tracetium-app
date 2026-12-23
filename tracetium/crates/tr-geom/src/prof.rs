//! Stage profiler for tile re-pours (DESIGN.md §6t, run 32). Compiled only
//! with the `prof` feature; without it [`stage!`] is the bare expression, so
//! normal builds carry no timing code. Thread-safe (tiles pour in parallel):
//! per stage the summed CPU time (ns) and the call count in atomics.

/// Stage names, in pipeline order.
pub const STAGES: &[&str] = &[
    "subject",   // zone ∩ margin rect
    "query",     // index query + candidate sort
    "obstacles", // obstacle / relief shapes built and added to the overlay
    "overlay",   // the big difference
    "open_in",   // min-width erosion
    "open_out",  // min-width dilation
    "open_fix",  // slit holes, spikes, ∩ copper
    "clip",      // ∩ tile rect + split_pinched + sort
    "anchors",   // anchored_pieces
    "areas",     // piece areas
    "sides",     // seam edges
    "connect",   // global connectivity + islands
    "xor",       // changed-copper bboxes of re-poured tiles (wall time)
    "inflate",   // (inside obstacles) obstacle / relief shape construction only
    "patches",   // (inside open_fix) corner_patches
    "cusps",     // (inside open_fix) cusp_caps
    "neck_ov",   // (inside open_fix) union_minus_within + spikes / specks
];

#[cfg(feature = "prof")]
mod imp {
    use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
    const N: usize = 17;
    #[allow(clippy::declare_interior_mutable_const)]
    const Z: AtomicU64 = AtomicU64::new(0);
    static T: [AtomicU64; N] = [Z; N];
    static C: [AtomicU64; N] = [Z; N];
    pub fn add(stage: usize, d: std::time::Duration) {
        T[stage].fetch_add(d.as_nanos() as u64, Relaxed);
        C[stage].fetch_add(1, Relaxed);
    }
    /// (stage, total ns, calls) since the last `take`, then reset.
    pub fn take() -> Vec<(&'static str, u64, u64)> {
        (0..N)
            .map(|i| {
                (
                    super::STAGES[i],
                    T[i].swap(0, Relaxed),
                    C[i].swap(0, Relaxed),
                )
            })
            .collect()
    }
}
#[cfg(feature = "prof")]
pub use imp::{add, take};

/// `stage!(k, expr)`: time `expr` under stage `k` (index into [`STAGES`]) when
/// the `prof` feature is on.
#[macro_export]
#[doc(hidden)]
macro_rules! stage {
    ($k:expr, $e:expr) => {{
        #[cfg(feature = "prof")]
        let __t = std::time::Instant::now();
        let __r = $e;
        #[cfg(feature = "prof")]
        $crate::prof::add($k, __t.elapsed());
        __r
    }};
}
