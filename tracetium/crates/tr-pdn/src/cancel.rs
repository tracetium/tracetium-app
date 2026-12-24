//! Cancelling a running computation from another thread.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

/// A flag that asks a running [`crate::solve_dc_cancellable`] to stop. Clones share the flag: keep one, hand one to
/// the thread that computes, and call [`CancelToken::cancel`] when the result is no longer wanted. The computation
/// then returns [`crate::PdnError::Cancelled`] at its next check, within one step of its iterative solver or one
/// mesh of a copper layer.
#[derive(Debug, Clone, Default)]
pub struct CancelToken(Arc<AtomicBool>);

impl CancelToken {
    /// A token that is not cancelled.
    pub fn new() -> Self {
        Self::default()
    }

    /// Asks every computation holding a clone of this token to stop. It cannot be undone.
    pub fn cancel(&self) {
        self.0.store(true, Ordering::Relaxed);
    }

    /// Whether [`CancelToken::cancel`] was called on this token or a clone of it.
    pub fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::Relaxed)
    }
}
