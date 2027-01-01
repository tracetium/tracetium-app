//! Length tuning without a limit: the pattern fills the stretch between the grab point and the cursor, whatever the
//! target is ([`TuneSession::clip_to_target`] off). Also the length the smallest bump adds, which says whether a rest
//! is too small for a bump of its own. A child module of `tune`; it uses its placement.
use super::*;

/// Corner factor of the bumps of `s`: the length of a corner per unit of the chamfer.
fn corner_factor(s: &MeanderSettings) -> f64 {
    if s.arcs {
        HALF_PI
    } else {
        SQRT2
    }
}

impl MeanderSettings {
    /// Extra length of one bump of amplitude `a`.
    fn bump_added(&self, a: Coord) -> f64 {
        let c = (self.chamfer.min(self.spacing / 2) as f64).min(a as f64 / 2.0);
        let (w, k) = (self.spacing as f64 - 2.0 * c, corner_factor(self));
        Bump {
            c,
            w,
            a: a as f64,
            k,
        }
        .added()
    }

    /// Extra length of the smallest bump the pattern has ([`Self::min_amplitude`]). A pattern that is short by less
    /// has no room to change one of its bumps, however long the stretch is.
    pub fn smallest_step(&self) -> f64 {
        self.bump_added(self.min_amplitude)
    }

    /// Extra length no stretch of `length` can hold, a whole number of bumps of the full height: aiming at it fills
    /// the stretch with bumps of that height (lower ones only where something is in the way).
    fn fill_need(&self, length: f64) -> f64 {
        let full = self.bump_added(self.max_amplitude.max(self.min_amplitude));
        full * ((length / self.spacing.max(1) as f64).ceil() + 1.0)
    }
}

impl TuneSession<'_> {
    /// What a placement aims at: the target, or – filling – more than the chain can take. The corners then keep their
    /// chamfer: a smaller one would only make the bumps longer.
    pub(super) fn aim(&self, total: f64) -> (MeanderSettings, f64) {
        if self.clip_to_target {
            return (self.settings, self.target);
        }
        let s = MeanderSettings {
            chamfer_fallback: false,
            ..self.settings
        };
        let base = self.base_length().unwrap_or(total);
        (s, base + s.fill_need(total))
    }

    /// [`Self::update`] with the clip off: one placement, packed from the grab point; it runs without the effort cap.
    pub(super) fn update_fill(&mut self, s0: f64, s1: f64, rev: bool) -> &ChainTune {
        self.pending = false;
        self.attempts.set_cap(None);
        let filled = self.tune_window_memo(s0, s1, rev, Placement::Packed, false);
        let t = filled.unwrap_or_else(|| self.untuned());
        self.last.insert(t)
    }
}
