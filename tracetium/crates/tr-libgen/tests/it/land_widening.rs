//! Q-202 (N-073, spec X1-ext-rows-2026-11-19.md §3): widening a tolerance with a FIXED lower bound (only L max /
//! W max grows) never shrinks Z or X – raw or rounded, every land kind, density and profile.
//!
//! Why it holds: the crate's land maths (IPC-7351B form, `land` in src/lib.rs) is
//!   Zmax = Lmin + 2·Jt + √(C_L² + F² + P²),   Xmax = Wmin + 2·Js + √(C_W² + F_x² + P²)
//! with C_L = Lmax − Lmin and C_W = Wmax − Wmin. With Lmin / Wmin fixed only the root grows, and every rounding mode
//! of the crate (nearest, up, two-step) is non-decreasing, so Z / X cannot shrink. The terminal length T does not
//! enter Z or X at all.
//!
//! Documented NON-invariant: a SYMMETRIC widening lowers Lmin by δ but grows the root by less than δ, so Z (and X
//! for W) can shrink – this follows the cited formula and is not a bug (N-073). `symmetric_widening_may_shrink`
//! pins the reported vector so the behaviour stays visible.

use tr_libgen::{land, Density, FilletFamily, LandKind, Profile, Range};

const PROFILES: [Profile; 2] = [Profile::Ipc, Profile::RefEda];

const KINDS: [(LandKind, FilletFamily); 8] = [
    (LandKind::ChipResistor, FilletFamily::ChipGe0603),
    (LandKind::Chip, FilletFamily::ChipGe0603),
    (LandKind::ChipFine, FilletFamily::ChipGe0603),
    (LandKind::ChipSmall, FilletFamily::ChipLt0603),
    (LandKind::Melf, FilletFamily::Melf),
    (LandKind::GullWing, FilletFamily::GullWing),
    (LandKind::GullWingSmallSot, FilletFamily::GullWing),
    (LandKind::NoLead, FilletFamily::NoLead),
];

const PITCHES: [Option<f64>; 4] = [None, Some(0.5), Some(0.65), Some(1.27)];

/// xorshift64* – deterministic, no extra crate.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_f491_4f6c_dd1d)
    }
    /// Uniform in [a, b), rounded to 0.001 mm like a datasheet value.
    fn mm(&mut self, a: f64, b: f64) -> f64 {
        let u = (self.next() >> 11) as f64 / (1u64 << 53) as f64;
        ((a + u * (b - a)) * 1000.0).round() / 1000.0
    }
}

/// How much T max can grow while two terminals still fit into the span (L min > 2·T max).
fn room(l: Range, t: f64) -> f64 {
    l.min / 2.0 - t
}

/// A valid baseline (L min > 2·T max, all positive) with its own tolerances.
fn baseline(r: &mut Rng, kind: LandKind) -> (Range, Range, Range) {
    let (l_lo, l_hi, w_lo, w_hi) = match kind {
        LandKind::GullWing | LandKind::GullWingSmallSot => (1.6, 20.0, 0.15, 0.6),
        LandKind::NoLead => (1.0, 10.0, 0.18, 0.5),
        LandKind::ChipSmall => (0.4, 1.6, 0.2, 0.8),
        _ => (1.0, 7.0, 0.3, 6.0),
    };
    let l_min = r.mm(l_lo, l_hi);
    let l = Range::new(l_min, l_min + r.mm(0.0, 0.4));
    let t_min = r.mm(0.05, l.min / 3.0);
    let t = Range::new(t_min, t_min + r.mm(0.0, room(l, t_min).min(0.4) / 2.0));
    let w_min = r.mm(w_lo, w_hi);
    let w = Range::new(w_min, w_min + r.mm(0.0, 0.2));
    (l, t, w)
}

#[test]
fn fixed_lower_bound_widening_never_shrinks_z_or_x() {
    let mut r = Rng(0x7351_b202);
    let mut checked = 0usize;
    let mut failures = Vec::new();
    for case in 0..512 {
        for &(kind, family) in &KINDS {
            let (l, t, w) = baseline(&mut r, kind);
            let grow = r.mm(0.001, 0.5);
            let l_wide = Range {
                min: l.min,
                max: l.max + grow,
            };
            let w_wide = Range {
                min: w.min,
                max: w.max + grow,
            };
            let t_wide = Range {
                min: t.min,
                max: t.max + grow.min(room(l, t.max) / 2.0),
            };
            assert!(t_wide.max > t.max, "T grows: {t:?}");
            assert!(l.min > 2.0 * t_wide.max, "terminals fit: {l:?} {t_wide:?}");
            for d in Density::ALL {
                for pitch in PITCHES {
                    for profile in PROFILES {
                        let base = land(l, t, w, kind, family, d, pitch, profile);
                        let wl = land(l_wide, t, w, kind, family, d, pitch, profile);
                        let ww = land(l, t, w_wide, kind, family, d, pitch, profile);
                        let wt = land(l, t_wide, w, kind, family, d, pitch, profile);
                        checked += 1;
                        let mut bad = |what: &str, before: f64, after: f64| {
                            if after < before && failures.len() < 12 {
                                failures.push(format!(
                                    "case {case} {kind:?} {d:?} pitch {pitch:?} {profile:?} L={l:?} T={t:?} W={w:?} \
                                     grow {grow}: {what} {before} -> {after}"
                                ));
                            }
                        };
                        bad("raw Z (L max grows)", base.raw.0, wl.raw.0);
                        bad("Z (L max grows)", base.z, wl.z);
                        bad("raw X (W max grows)", base.raw.2, ww.raw.2);
                        bad("X (W max grows)", base.x, ww.x);
                        // T enters neither Z nor X: they stay exactly equal
                        if (wt.raw.0 != base.raw.0
                            || wt.raw.2 != base.raw.2
                            || wt.z != base.z
                            || wt.x != base.x)
                            && failures.len() < 12
                        {
                            failures.push(format!(
                                "case {case} {kind:?} {d:?} {profile:?}: T widening changed Z/X {:?} -> {:?}",
                                (base.z, base.x),
                                (wt.z, wt.x)
                            ));
                        }
                    }
                }
            }
        }
    }
    assert_eq!(
        checked,
        512 * KINDS.len() * 3 * PITCHES.len() * PROFILES.len()
    );
    assert!(
        failures.is_empty(),
        "{} of {checked} widenings shrank Z/X:\n{}",
        failures.len(),
        failures.join("\n")
    );
}

/// The reported vector (reviews/Q-187.execution.md, N-073): RefEDA profile, gull wing, nominal density, pitch 0.5,
/// L = 6, T = 0.5, W = 0.3 nominal.
///   Z = 6 + 2·0.35 + √(0 + 0.1² + 0.1²) = 6.7 + 0.141421 = 6.841421 → 6.85 (nearest 0.05)
///   L → [5.96, 6.04]: Z = 5.96 + 0.7 + √(0.08² + 0.1² + 0.1²) = 6.66 + 0.162481 = 6.822481 → 6.80
///   X = 0.3 + 2·(−0.02) + 0.141421 = 0.401421; W → [0.26, 0.34]: X = 0.26 − 0.04 + 0.162481 = 0.382481
/// Symmetric widening lowers Z / X here – documented non-invariant of the cited formula, NOT a bug.
#[test]
fn symmetric_widening_may_shrink() {
    let (kind, family, d, pitch, profile) = (
        LandKind::GullWing,
        FilletFamily::GullWing,
        Density::Nominal,
        Some(0.5),
        Profile::RefEda,
    );
    let (l, t, w) = (Range::nom(6.0), Range::nom(0.5), Range::nom(0.3));
    let base = land(l, t, w, kind, family, d, pitch, profile);
    let sym_l = land(
        Range::new(5.96, 6.04),
        t,
        w,
        kind,
        family,
        d,
        pitch,
        profile,
    );
    let sym_w = land(
        l,
        t,
        Range::new(0.26, 0.34),
        kind,
        family,
        d,
        pitch,
        profile,
    );
    let near = |a: f64, b: f64| (a - b).abs() < 1e-9;
    assert!(
        near(base.raw.0, 6.7 + 0.02f64.sqrt()),
        "raw Z {}",
        base.raw.0
    );
    assert_eq!(base.z, 6.85);
    assert!(
        near(sym_l.raw.0, 6.66 + 0.0264f64.sqrt()),
        "raw Z {}",
        sym_l.raw.0
    );
    assert_eq!(sym_l.z, 6.8);
    assert!(
        near(base.raw.2, 0.26 + 0.02f64.sqrt()),
        "raw X {}",
        base.raw.2
    );
    assert!(
        near(sym_w.raw.2, 0.22 + 0.0264f64.sqrt()),
        "raw X {}",
        sym_w.raw.2
    );
    assert!(sym_w.raw.2 < base.raw.2);
    // the same widening with the lower bound kept grows Z / X instead
    let fixed_l = land(Range::new(6.0, 6.08), t, w, kind, family, d, pitch, profile);
    let fixed_w = land(l, t, Range::new(0.3, 0.38), kind, family, d, pitch, profile);
    assert!(fixed_l.raw.0 > base.raw.0 && fixed_l.z >= base.z);
    assert!(fixed_w.raw.2 > base.raw.2 && fixed_w.x >= base.x);
}
