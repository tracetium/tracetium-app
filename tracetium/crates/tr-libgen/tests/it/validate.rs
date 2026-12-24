//! Q-203 / Q-204: the checked entry points reject dimensions that give negative, infinite or NaN pads (the reported
//! vectors from reviews/Q-187.execution.md) and accept every package the existing tests generate, unchanged.

use tr_libgen::{
    generate, land, try_generate, try_land, validate_package, ChipKind, Density, DimError,
    FilletFamily, LandKind, Package, Profile, Range, MAX_DIM,
};

const PROFILES: [Profile; 2] = [Profile::Ipc, Profile::RefEda];
const DENSITIES: [Density; 3] = [Density::Most, Density::Nominal, Density::Least];

fn chip(l: f64, t: f64, w: f64) -> Package {
    Package::Chip {
        kind: ChipKind::Resistor,
        l: Range::nom(l),
        w: Range::nom(w),
        t: Range::nom(t),
        h: Range::nom(1.0),
    }
}

fn gull_wing(span: Range, foot: Range, lead: Range) -> Package {
    Package::DualRow {
        pins: 8,
        pitch: 0.5,
        span,
        foot,
        lead,
        body_len: Range::nom(3.0),
        body_wid: Range::nom(4.4),
        h: Range::nom(1.2),
        standoff: 0.05,
        positions: None,
        prefix: "SOP".into(),
    }
}

fn dual_row(pins: usize, positions: Option<Vec<usize>>) -> Package {
    Package::DualRow {
        pins,
        pitch: 0.5,
        span: Range::nom(6.0),
        foot: Range::nom(0.5),
        lead: Range::nom(0.3),
        body_len: Range::nom(3.0),
        body_wid: Range::nom(4.4),
        h: Range::nom(1.2),
        standoff: 0.05,
        positions,
        prefix: "SOP".into(),
    }
}

fn quad(pins: usize) -> Package {
    Package::Quad {
        pins,
        pitch: 0.5,
        span: Range::nom(6.0),
        foot: Range::nom(0.5),
        lead: Range::nom(0.3),
        body: Range::nom(4.0),
        h: Range::nom(1.2),
        standoff: 0.05,
        no_lead: false,
        ep: None,
    }
}

#[test]
fn q203_negative_width_reported_vector_is_rejected() {
    // reported: chip resistor L=6, T=.5, W=-1 (nominal) gave X = -0.9 (Ipc/N) and -0.95 (RefEda/N) without an error
    let p = chip(6.0, 0.5, -1.0);
    for profile in PROFILES {
        let unchecked = generate(&p, Density::Nominal, profile, None);
        assert!(
            unchecked.land.x < 0.0,
            "the unchecked path still shows the bug the check guards against"
        );
        assert_eq!(
            try_generate(&p, Density::Nominal, profile, None),
            Err(DimError::NotPositive {
                what: "Body width W",
                value: -1.0
            })
        );
    }
}

#[test]
fn q203_negative_and_zero_dimensions_are_rejected_everywhere() {
    for (p, what) in [
        (chip(-6.0, 0.5, 3.0), "Body length L"),
        (chip(6.0, -0.5, 3.0), "Terminal length T"),
        (chip(0.0, 0.5, 3.0), "Body length L"),
        (chip(6.0, 0.5, 0.0), "Body width W"),
    ] {
        for profile in PROFILES {
            for d in DENSITIES {
                match try_generate(&p, d, profile, None) {
                    Err(DimError::NotPositive { what: w, .. }) => assert_eq!(w, what),
                    other => panic!("{what}: expected NotPositive, got {other:?}"),
                }
            }
        }
    }
    let r = try_land(
        Range::nom(6.0),
        Range::nom(0.5),
        Range::new(-1.0, 0.3),
        LandKind::GullWing,
        FilletFamily::GullWing,
        Density::Nominal,
        Some(0.5),
        Profile::RefEda,
    );
    assert!(
        matches!(
            r,
            Err(DimError::NotPositive {
                what: "Terminal width W",
                ..
            })
        ),
        "{r:?}"
    );
    let r = validate_package(&gull_wing(
        Range::nom(6.0),
        Range::nom(0.5),
        Range::nom(-0.3),
    ));
    assert!(
        matches!(
            r,
            Err(DimError::NotPositive {
                what: "Lead width b",
                ..
            })
        ),
        "{r:?}"
    );
}

#[test]
fn q203_terminals_longer_than_half_the_span_are_rejected() {
    // T = 3.5 on L = 6: the two end caps overlap, S_min = -1 – the unchecked maths returns a footprint anyway
    let p = chip(6.0, 3.5, 3.0);
    let _ = generate(&p, Density::Nominal, Profile::Ipc, None);
    assert_eq!(
        try_generate(&p, Density::Nominal, Profile::Ipc, None),
        Err(DimError::TerminalsOverlap {
            span: 6.0,
            terminal: 3.5
        })
    );
    let r = validate_package(&gull_wing(
        Range::nom(6.0),
        Range::new(0.4, 3.0),
        Range::nom(0.3),
    ));
    assert!(matches!(r, Err(DimError::TerminalsOverlap { .. })), "{r:?}");
}

#[test]
fn q204_overflowing_finite_inputs_are_rejected() {
    // reported: W = f64::MAX gave X = inf; T = f64::MAX gave raw G = NaN (both profiles)
    let wide = chip(6.0, 0.5, f64::MAX);
    let long = chip(6.0, f64::MAX, 3.0);
    for profile in PROFILES {
        assert!(generate(&wide, Density::Nominal, profile, None)
            .land
            .x
            .is_infinite());
        assert!(generate(&long, Density::Nominal, profile, None)
            .land
            .raw
            .1
            .is_nan());
        assert_eq!(
            try_generate(&wide, Density::Nominal, profile, None),
            Err(DimError::TooLarge {
                what: "Body width W",
                value: f64::MAX
            })
        );
        assert_eq!(
            try_generate(&long, Density::Nominal, profile, None),
            Err(DimError::TooLarge {
                what: "Terminal length T",
                value: f64::MAX
            })
        );
    }
    for v in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        let r = try_generate(&chip(6.0, 0.5, v), Density::Nominal, Profile::Ipc, None);
        assert!(
            matches!(
                r,
                Err(DimError::NotFinite {
                    what: "Body width W",
                    ..
                })
            ),
            "{v}: {r:?}"
        );
    }
    let r = try_generate(
        &chip(MAX_DIM * 1.5, 0.5, 3.0),
        Density::Nominal,
        Profile::Ipc,
        None,
    );
    assert!(matches!(r, Err(DimError::TooLarge { .. })), "{r:?}");
}

#[test]
fn valid_packages_pass_unchanged() {
    let r = Range::new;
    let packages = [
        Package::Chip {
            kind: ChipKind::Resistor,
            l: r(1.5, 1.7),
            w: r(0.7, 0.9),
            t: r(0.2, 0.5),
            h: Range::nom(0.55),
        },
        Package::Chip {
            kind: ChipKind::Inductor,
            l: r(0.95, 1.05),
            w: r(0.45, 0.55),
            t: r(0.15, 0.35),
            h: Range::nom(0.4),
        },
        Package::Melf {
            kind: ChipKind::Diode,
            l: r(3.3, 3.7),
            d: r(1.3, 1.5),
            t: r(0.3, 0.5),
        },
        gull_wing(r(5.8, 6.2), r(0.4, 1.27), r(0.31, 0.51)),
        Package::DualRow {
            pins: 3,
            pitch: 0.95,
            span: r(2.1, 2.64),
            foot: r(0.3, 0.6),
            lead: r(0.3, 0.5),
            body_len: r(2.8, 3.04),
            body_wid: r(1.2, 1.4),
            h: Range::nom(1.12),
            standoff: 0.01,
            positions: Some(vec![1, 3, 5]),
            prefix: "SOT".into(),
        },
        Package::Quad {
            pins: 16,
            pitch: 0.5,
            span: r(2.9, 3.1),
            foot: r(0.3, 0.5),
            lead: r(0.18, 0.3),
            body: r(2.9, 3.1),
            h: Range::nom(0.8),
            standoff: 0.0,
            no_lead: true,
            ep: Some((1.7, 1.7)),
        },
        Package::Quad {
            pins: 44,
            pitch: 0.8,
            span: r(11.75, 12.25),
            foot: r(0.45, 0.75),
            lead: r(0.3, 0.45),
            body: r(9.9, 10.1),
            h: Range::nom(1.2),
            standoff: 0.05,
            no_lead: false,
            ep: None,
        },
    ];
    for p in &packages {
        for profile in PROFILES {
            for d in DENSITIES {
                let checked = try_generate(p, d, profile, Some("X"));
                assert_eq!(
                    checked,
                    Ok(generate(p, d, profile, Some("X"))),
                    "{p:?} {profile:?} {d:?}"
                );
            }
        }
    }
    let args = (
        r(5.8, 6.2),
        r(0.4, 1.27),
        r(0.31, 0.51),
        LandKind::GullWing,
        FilletFamily::GullWing,
        Density::Nominal,
        Some(1.27),
        Profile::RefEda,
    );
    assert_eq!(
        try_land(args.0, args.1, args.2, args.3, args.4, args.5, args.6, args.7),
        Ok(land(
            args.0, args.1, args.2, args.3, args.4, args.5, args.6, args.7
        ))
    );
}

#[test]
fn errors_read_as_sentences() {
    let e = try_generate(&chip(6.0, 0.5, -1.0), Density::Nominal, Profile::Ipc, None).unwrap_err();
    assert_eq!(
        e.to_string(),
        "Body width W must be greater than 0 mm (is -1 mm)"
    );
    let e = DimError::TerminalsOverlap {
        span: 6.0,
        terminal: 3.5,
    };
    assert_eq!(
        e.to_string(),
        "two terminals of 3.5 mm do not fit into the span of 6 mm"
    );
}

#[test]
fn q247_oversized_dual_row_pins_are_rejected() {
    // pins = usize::MAX: the unchecked maths aborts (positions None) or overflows 2 * pins (positions Some);
    // the checked path rejects with BadPins before any allocation, no panic.
    for positions in [None, Some(vec![1]), Some(vec![usize::MAX])] {
        let p = dual_row(usize::MAX, positions);
        assert_eq!(
            try_generate(&p, Density::Nominal, Profile::Ipc, None),
            Err(DimError::BadPins {
                what: "Pins",
                pins: usize::MAX
            })
        );
    }
}

#[test]
fn q247_pin_count_boundary() {
    assert_eq!(
        validate_package(&dual_row(tr_libgen::validate::MAX_PINS, None)),
        Ok(())
    );
    assert_eq!(
        validate_package(&dual_row(tr_libgen::validate::MAX_PINS + 1, None)),
        Err(DimError::BadPins {
            what: "Pins",
            pins: tr_libgen::validate::MAX_PINS + 1
        })
    );
}

#[test]
fn q247_oversized_quad_pins_are_rejected() {
    // usize::MAX - 3 is a multiple of 4, so it passes the % 4 check; without the bound it aborts at
    // Vec::with_capacity(pins + 1) in generate.
    let pins = usize::MAX - 3;
    assert_eq!(
        try_generate(&quad(pins), Density::Nominal, Profile::Ipc, None),
        Err(DimError::BadPins { what: "Pins", pins })
    );
}

#[test]
fn q247_position_list_must_name_every_pin() {
    // a list shorter than the pin count is the cardinality error
    assert_eq!(
        validate_package(&dual_row(3, Some(vec![1]))),
        Err(DimError::BadPins {
            what: "Pin positions",
            pins: 1
        })
    );
    // a full-length list with a position beyond the 2 x n frame is still the range error
    assert_eq!(
        validate_package(&dual_row(3, Some(vec![7, 2, 4]))),
        Err(DimError::BadPins {
            what: "Pin position",
            pins: 7
        })
    );
    // a position that would overflow 2 * pins (if the bound were ever lifted) is caught by the range check
    assert_eq!(
        validate_package(&dual_row(3, Some(vec![usize::MAX]))),
        Err(DimError::BadPins {
            what: "Pin position",
            pins: usize::MAX
        })
    );
}

#[test]
fn q247_duplicate_positions_are_rejected() {
    for (positions, value) in [(vec![1, 1, 3], 1), (vec![3, 1, 3], 3)] {
        let p = dual_row(3, Some(positions));
        let expected = DimError::Duplicate {
            what: "Pin position",
            value,
        };
        assert_eq!(validate_package(&p), Err(expected.clone()));
        assert_eq!(
            try_generate(&p, Density::Nominal, Profile::Ipc, None),
            Err(expected)
        );
    }
}

#[test]
fn q247_duplicate_error_reads_as_a_sentence() {
    let e = DimError::Duplicate {
        what: "Pin position",
        value: 3,
    };
    assert_eq!(e.to_string(), "Pin position 3 appears more than once");
}

#[test]
fn a_smallest_value_above_the_largest_is_rejected() {
    // Range::new sorts its two values; a struct made directly can hold them the wrong way round. The land maths then
    // takes max - min as a negative tolerance
    let reversed = |min: f64, max: f64| Range { min, max };
    let ok = [Range::nom(6.0), Range::nom(0.5), Range::nom(0.3)];
    for (axis, what, bad) in [
        (0, "Terminal span L", reversed(6.2, 5.8)),
        (1, "Terminal length T", reversed(0.6, 0.4)),
        (2, "Terminal width W", reversed(0.4, 0.2)),
    ] {
        let mut r = ok;
        r[axis] = bad;
        let (min, max) = (bad.min, bad.max);
        assert_eq!(
            try_land(
                r[0],
                r[1],
                r[2],
                LandKind::GullWing,
                FilletFamily::GullWing,
                Density::Nominal,
                Some(0.5),
                Profile::Ipc,
            ),
            Err(DimError::Reversed { what, min, max })
        );
    }
    let height = Package::Chip {
        kind: ChipKind::Resistor,
        l: Range::nom(6.0),
        w: Range::nom(3.0),
        t: Range::nom(0.5),
        h: reversed(0.6, 0.0),
    };
    let e = validate_package(&height).unwrap_err();
    assert_eq!(
        e.to_string(),
        "Height H: the smallest value 0.6 mm is above the largest 0 mm"
    );
}
