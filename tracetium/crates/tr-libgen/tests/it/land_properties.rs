//! Q-187: deterministic geometry checks and literal acceptance regressions.
//! Formula source: ../src/lib.rs module docs (IPC-7351B RSS equations and
//! tables 3-2..3-22, explicitly UNVERIFIED there). These are formula-derived
//! examples, not independent measurements or a standards-conformance claim.
use tr_libgen::{
    generate, land, try_generate, try_land, ChipKind, Density, FilletFamily, GenFootprint, Land,
    LandKind, Package, Profile, Range,
};

const SEED: u64 = 0x7351_b187;
const EPS: f64 = 1e-4;

// N-073 / X1 section 3: only upper endpoints grow in the non-shrinking
// assertions. land_widening.rs preserves symmetric widening as a non-invariant.

fn finite(a: Land) -> bool {
    [a.z, a.g, a.x, a.raw.0, a.raw.1, a.raw.2, a.pad_length()]
        .iter()
        .all(|v| v.is_finite())
}

fn geometry(fp: &GenFootprint) -> bool {
    finite(fp.land)
        && fp.pads.iter().all(|p| {
            [p.x, p.y, p.size_x, p.size_y, p.rotation]
                .iter()
                .all(|v| v.is_finite())
                && p.size_x > 0.0
                && p.size_y > 0.0
                && fp.pads.iter().any(|q| {
                    let (px, py) = p.extent();
                    let (qx, qy) = q.extent();
                    (p.x + q.x).abs() <= EPS + 1e-12
                        && (p.y + q.y).abs() <= EPS + 1e-12
                        && (px - qx).abs() <= EPS + 1e-12
                        && (py - qy).abs() <= EPS + 1e-12
                        && p.form == q.form
                })
        })
}

fn next(state: &mut u64) -> f64 {
    *state = state.wrapping_mul(6364136223846793005).wrapping_add(1);
    ((*state >> 32) as u32 as f64) / u32::MAX as f64
}

#[test]
fn seeded_valid_land_and_opposite_pad_geometry() {
    let mut state = SEED;
    for i in 0..1024 {
        let chip = i < 512;
        let l0 = if chip { 1.6 } else { 5.0 } + 5.0 * next(&mut state);
        let spread = if i % 8 == 0 {
            0.0
        } else {
            0.1 * next(&mut state)
        };
        let l = Range::new(l0, l0 + spread);
        let t = Range::new(0.2, 0.2 + spread);
        let pitch = [0.6249, 0.625, 0.6251, 0.9499, 0.95, 0.9501, 1.27][i % 7];
        let w0 = 0.2 + 0.1 * next(&mut state);
        let w = Range::new(w0, w0 + spread);
        let pins = 4 * (1 + i % 8);
        let pkg = if chip {
            Package::Chip {
                kind: if i % 2 == 0 {
                    ChipKind::Resistor
                } else {
                    ChipKind::Capacitor
                },
                l,
                w,
                t,
                h: Range::nom(0.8),
            }
        } else if i % 2 == 0 {
            Package::DualRow {
                pins,
                pitch,
                span: l,
                foot: t,
                lead: w,
                body_len: Range::nom(pins as f64 * pitch / 2.0),
                body_wid: Range::nom(l0 - 1.0),
                h: Range::nom(1.0),
                standoff: 0.1,
                positions: None,
                prefix: "SOP".into(),
            }
        } else {
            Package::Quad {
                pins,
                pitch,
                span: l,
                foot: t,
                lead: w,
                body: Range::nom(l0 - 1.0),
                h: Range::nom(1.0),
                standoff: 0.1,
                no_lead: false,
                ep: None,
            }
        };
        for d in Density::ALL {
            for profile in [Profile::Ipc, Profile::RefEda] {
                let fp = generate(&pkg, d, profile, None);
                let a = fp.land;
                assert!(geometry(&fp) && a.z > a.g && a.x > 0.0
                    && a.pad_length() > 0.0 && a.raw.0 > a.raw.1 && a.raw.2 > 0.0,
                    "seed={SEED:x} case={i} density={d:?} profile={profile:?} pkg={pkg:?} land={a:?}");
            }
        }
    }
}

#[test]
fn hand_worked_vectors() {
    // Zero tolerances: CL=CT=CW=CS=0, Smax'=L-2T. IPC F=.05, P=.025,
    // RSS=.05590169943749474. Nominal chip JT/JH/JS=.35/0/0.
    // L=1.6,T=.3,W=.8 => raw=(2.3559016994,.9440983006,.8559016994).
    // IPC Z/X ceil and G floor to .05 => (2.4,.9,.9).
    // Toleranced chip L=1.5..1.7,T=.2...3,W=.7...9:
    // CL=.2,CT=.1,CW=.2,CS=sqrt(.06)=.2449489742783178;
    // Smin=.9,Smax=1.3,Smax'=1.222474487139159;
    // raw Z=1.5+.7+sqrt(.043125), G=Smax'-sqrt(.063125),
    // X=.7+sqrt(.043125); grid=(2.45,.95,.95).
    // Gull-wing L=6,T=.5,W=.3, zero tolerances, nominal JT/JH=.35/.35:
    // Smax'=5; coarse pitch JS=.03 => (6.7559016994,4.2440983006,.4159016994),
    // grid=(6.8,4.2,.45); fine pitch JS=-.02 => X=.3159016994 -> .35.
    // Reference resistor uses same F/P but nearest .05 => (2.35,.95,.85).
    let cases = [
        (
            Range::nom(1.6),
            Range::nom(0.3),
            Range::nom(0.8),
            false,
            1.27,
            Profile::Ipc,
            [2.355901699437495, 0.9440983005625053, 0.8559016994374948],
            [2.4, 0.9, 0.9],
        ),
        (
            Range::new(1.5, 1.7),
            Range::new(0.2, 0.3),
            Range::new(0.7, 0.9),
            false,
            1.27,
            Profile::Ipc,
            [2.407665596572952, 0.9712275966111367, 0.907665596572952],
            [2.45, 0.95, 0.95],
        ),
        (
            Range::nom(6.0),
            Range::nom(0.5),
            Range::nom(0.3),
            true,
            1.27,
            Profile::Ipc,
            [6.755901699437495, 4.244098300562505, 0.4159016994374947],
            [6.8, 4.2, 0.45],
        ),
        (
            Range::nom(6.0),
            Range::nom(0.5),
            Range::nom(0.3),
            true,
            0.5,
            Profile::Ipc,
            [6.755901699437495, 4.244098300562505, 0.3159016994374947],
            [6.8, 4.2, 0.35],
        ),
        (
            Range::nom(1.6),
            Range::nom(0.3),
            Range::nom(0.8),
            false,
            1.27,
            Profile::RefEda,
            [2.355901699437495, 0.9440983005625053, 0.8559016994374948],
            [2.35, 0.95, 0.85],
        ),
    ];
    for (i, (l, t, w, gull, pitch, profile, raw, rounded)) in cases.into_iter().enumerate() {
        let (kind, family) = if gull {
            (LandKind::GullWing, FilletFamily::GullWing)
        } else {
            (LandKind::ChipResistor, FilletFamily::ChipGe0603)
        };
        let a = land(
            l,
            t,
            w,
            kind,
            family,
            Density::Nominal,
            Some(pitch),
            profile,
        );
        for (got, want) in [a.raw.0, a.raw.1, a.raw.2, a.z, a.g, a.x]
            .into_iter()
            .zip(raw.into_iter().chain(rounded))
        {
            assert!(
                (got - want).abs() < 1e-12,
                "vector={i} got={got} want={want}"
            );
        }
    }
}

#[test]
fn tolerance_widening_never_shrinks_z_or_x() {
    let mut failures = Vec::new();
    for profile in [Profile::Ipc, Profile::RefEda] {
        for d in Density::ALL {
            for (kind, family) in [
                (LandKind::ChipResistor, FilletFamily::ChipGe0603),
                (LandKind::GullWing, FilletFamily::GullWing),
            ] {
                let base = [Range::nom(6.0), Range::nom(0.5), Range::nom(0.3)];
                let eval =
                    |r: [Range; 3]| land(r[0], r[1], r[2], kind, family, d, Some(0.5), profile);
                let a = eval(base);
                for axis in 0..3 {
                    {
                        let mut r = base;
                        r[axis].max += 0.04;
                        let b = eval(r);
                        if b.z + 1e-12 < a.z
                            || b.x + 1e-12 < a.x
                            || b.raw.0 + 1e-12 < a.raw.0
                            || b.raw.2 + 1e-12 < a.raw.2
                        {
                            failures.push(format!("seed={SEED:x} axis={axis} fixed_lower_bound ranges={r:?} kind={kind:?} d={d:?} profile={profile:?} before={a:?} after={b:?}"));
                        }
                    }
                }
            }
        }
    }
    assert!(
        failures.is_empty(),
        "{} failures: {failures:#?}",
        failures.len()
    );
}

#[test]
fn finite_extreme_inputs_do_not_produce_nonfinite_land_or_pads() {
    let cases = [
        Range::nom(0.0),
        Range::nom(-1.0),
        Range { min: 2.0, max: 1.0 },
        Range::nom(f64::MAX),
        Range::nom(f64::from_bits(1)),
        Range::nom(0.1),
    ];
    let mut failures = Vec::new();
    for (i, r) in cases.into_iter().enumerate() {
        for axis in 0..3 {
            for profile in [Profile::Ipc, Profile::RefEda] {
                let mut dims = [Range::nom(6.0), Range::nom(0.5), Range::nom(0.3)];
                dims[axis] = r;
                let pkg = Package::Chip {
                    kind: ChipKind::Resistor,
                    l: dims[0],
                    t: dims[1],
                    w: dims[2],
                    h: Range::nom(1.0),
                };
                let result = std::panic::catch_unwind(|| {
                    try_generate(&pkg, Density::Nominal, profile, None)
                });
                if !matches!(result, Ok(Err(_)))
                    && !matches!(result, Ok(Ok(ref fp)) if geometry(fp))
                {
                    failures.push(format!(
                        "case={i} axis={axis} profile={profile:?} pkg={pkg:?} land={:?}",
                        result.as_ref().map(|r| r.as_ref().map(|fp| fp.land))
                    ));
                }
                let checked_land = std::panic::catch_unwind(|| {
                    try_land(
                        dims[0],
                        dims[1],
                        dims[2],
                        LandKind::ChipResistor,
                        FilletFamily::ChipGe0603,
                        Density::Nominal,
                        None,
                        profile,
                    )
                });
                assert!(matches!(checked_land, Ok(Err(_)))
                    || matches!(checked_land, Ok(Ok(a)) if finite(a) && a.z > a.g && a.x > 0.0),
                    "case={i} axis={axis} profile={profile:?} dims={dims:?} result={checked_land:?}");
                // These inputs are unambiguously outside the checked API's
                // documented domain, independently of its implementation.
                if i == 0 || i == 1 || i == 3 || (i == 5 && axis == 0) {
                    assert!(matches!(result, Ok(Err(_))),
                        "invalid package accepted: case={i} axis={axis} profile={profile:?} pkg={pkg:?}");
                    assert!(matches!(checked_land, Ok(Err(_))),
                        "invalid land accepted: case={i} axis={axis} profile={profile:?} dims={dims:?}");
                }
            }
        }
    }
    // A checked error is valid; a panic or unusable successful result is not.
    assert!(
        failures.is_empty(),
        "{} failures: {failures:#?}",
        failures.len()
    );
}

#[test]
fn seeded_tolerance_widening_never_shrinks_z_or_x() {
    let mut state = SEED;
    let mut failed = 0;
    let mut examples = Vec::new();
    let mut checked = 0;
    for i in 0..1024 {
        let chip = i < 512;
        let l0 = if chip { 1.6 } else { 5.0 } + 5.0 * next(&mut state);
        let spread = if i % 8 == 0 {
            0.0
        } else {
            0.1 * next(&mut state)
        };
        let w0 = 0.2 + 0.1 * next(&mut state);
        let base = [
            Range::new(l0, l0 + spread),
            Range::new(0.2, 0.2 + spread),
            Range::new(w0, w0 + spread),
        ];
        let pitch = [0.6249, 0.625, 0.6251, 0.9499, 0.95, 0.9501, 1.27][i % 7];
        let (kind, family) = if chip {
            (
                if i % 2 == 0 {
                    LandKind::ChipResistor
                } else {
                    LandKind::Chip
                },
                FilletFamily::ChipGe0603,
            )
        } else {
            (LandKind::GullWing, FilletFamily::GullWing)
        };
        for d in Density::ALL {
            for profile in [Profile::Ipc, Profile::RefEda] {
                let eval =
                    |r: [Range; 3]| land(r[0], r[1], r[2], kind, family, d, Some(pitch), profile);
                let a = eval(base);
                for axis in 0..3 {
                    {
                        let mut widened = base;
                        widened[axis].max += 0.04;
                        let b = eval(widened);
                        checked += 1;
                        if b.z + 1e-12 < a.z
                            || b.x + 1e-12 < a.x
                            || b.raw.0 + 1e-12 < a.raw.0
                            || b.raw.2 + 1e-12 < a.raw.2
                        {
                            failed += 1;
                            // Keep output bounded while evaluating every expansion.
                            if examples.len() < 12 {
                                examples.push(format!("seed={SEED:x} case={i} axis={axis} fixed_lower_bound base={base:?} widened={widened:?} kind={kind:?} family={family:?} density={d:?} profile={profile:?} pitch={pitch} before={a:?} after={b:?}"));
                            }
                        }
                    }
                }
            }
        }
    }
    assert_eq!(checked, 1024 * 3 * 3 * 2);
    assert_eq!(
        failed, 0,
        "{failed}/{checked} tolerance expansions shrank: {examples:#?}"
    );
}
