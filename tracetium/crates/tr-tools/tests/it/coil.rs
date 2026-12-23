use serde::Deserialize;
use tr_tools::coil::{spiral_inductance_h, CoilError, SpiralCoil, SpiralShape, Winding};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Measurement {
    source_url: String,
    source_locator: String,
    diameter_convention: String,
    tolerance_reason: String,
    shape: Shape,
    turns: f64,
    outer_diameter_m: f64,
    width_m: f64,
    spacing_m: f64,
    inner_diameter_m: f64,
    measured_h: f64,
    role: Role,
    source_relative_accuracy: Option<f64>,
    measured_half_digit_h: Option<f64>,
    /// `(measured - calculated) / measured` as printed in the source for the same expression.
    published_relative_deviation: Option<f64>,
    relative_tolerance: f64,
}

/// What a row proves: `Acceptance` rows take their tolerance from the accuracy the source claims,
/// `Regression` rows have no such claim and only detect a change of our own result.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Role {
    Acceptance,
    Regression,
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum Shape {
    Square,
    Hexagonal,
    Octagonal,
    Circular,
}

#[test]
fn measurement_schema_rejects_obsolete_row_metadata() {
    let measurements: Vec<serde_json::Value> =
        serde_json::from_str(include_str!("../vectors/coil.json")).unwrap();
    assert!(!measurements.is_empty());
    for mut measurement in measurements {
        assert!(serde_json::from_value::<Measurement>(measurement.clone()).is_ok());
        measurement
            .as_object_mut()
            .unwrap()
            .insert("table_iv_row".into(), 2.into());
        let error = serde_json::from_value::<Measurement>(measurement)
            .err()
            .expect("obsolete metadata must not be silently ignored");
        assert!(error.to_string().contains("unknown field `table_iv_row`"));
    }
}

#[test]
fn published_measurements_include_a_pcb_scale_reference() {
    let measurements: Vec<Measurement> =
        serde_json::from_str(include_str!("../vectors/coil.json")).unwrap();
    assert!(measurements.iter().any(|m| m.outer_diameter_m >= 0.01));
}

#[test]
fn acceptance_tolerances_follow_from_the_source_accuracy() {
    let measurements: Vec<Measurement> =
        serde_json::from_str(include_str!("../vectors/coil.json")).unwrap();
    assert!(measurements.iter().any(|m| m.role == Role::Acceptance));
    for m in measurements {
        match (m.role, m.source_relative_accuracy, m.measured_half_digit_h) {
            (Role::Acceptance, Some(accuracy), Some(half_digit_h)) => {
                let derived = accuracy + half_digit_h / m.measured_h;
                // The vectors state the tolerance rounded to four decimals.
                assert!(
                    (m.relative_tolerance - derived).abs() <= 0.5e-4 + 1e-12,
                    "{}: tolerance {} vs source accuracy plus rounding {derived}",
                    m.source_locator,
                    m.relative_tolerance
                );
                assert!(m.published_relative_deviation.is_some());
            }
            (Role::Regression, None, None) => {
                assert!(m.tolerance_reason.starts_with("Regression row"));
            }
            (role, accuracy, half_digit_h) => panic!(
                "{}: {role:?} row with accuracy {accuracy:?} and half digit {half_digit_h:?}",
                m.source_locator
            ),
        }
    }
}

// Published measurements and geometry conventions are cited in vectors/coil.json.
#[test]
fn agrees_with_published_measurements() {
    let measurements: Vec<Measurement> =
        serde_json::from_str(include_str!("../vectors/coil.json")).unwrap();
    assert!(!measurements.is_empty());
    for measurement in measurements {
        assert!(measurement.source_url.starts_with("https://"));
        assert!(!measurement.source_locator.is_empty());
        assert!(!measurement.diameter_convention.is_empty());
        assert!(!measurement.tolerance_reason.is_empty());
        let shape = match measurement.shape {
            Shape::Square => SpiralShape::Square,
            Shape::Hexagonal => SpiralShape::Hexagonal,
            Shape::Octagonal => SpiralShape::Octagonal,
            Shape::Circular => SpiralShape::Circular,
        };
        for winding in [
            Winding::InnerDiameter {
                inner_diameter_m: measurement.inner_diameter_m,
            },
            Winding::Trace {
                width_m: measurement.width_m,
                spacing_m: measurement.spacing_m,
            },
        ] {
            let estimated_h = spiral_inductance_h(SpiralCoil {
                shape,
                turns: measurement.turns,
                outer_diameter_m: measurement.outer_diameter_m,
                winding,
            })
            .unwrap();
            let relative_error = (estimated_h / measurement.measured_h - 1.0).abs();
            assert!(
                relative_error <= measurement.relative_tolerance,
                "{} {}, {winding:?}: estimated {estimated_h:e} H, measured {:e} H",
                measurement.source_url,
                measurement.source_locator,
                measurement.measured_h
            );
            if let (Some(published), Some(half_digit_h)) = (
                measurement.published_relative_deviation,
                measurement.measured_half_digit_h,
            ) {
                // The source prints its own deviation for this expression to 0.1%. Ours may differ from it only
                // by the rounding of that figure and of the measured value.
                let deviation = 1.0 - estimated_h / measurement.measured_h;
                let rounding = 0.0005 + half_digit_h / measurement.measured_h;
                assert!(
                    (deviation - published).abs() <= rounding,
                    "{}, {winding:?}: deviation {deviation} vs published {published} (rounding {rounding})",
                    measurement.source_locator
                );
            }
        }
    }
}

const EXAMPLE: SpiralCoil = SpiralCoil {
    shape: SpiralShape::Square,
    turns: 4.0,
    outer_diameter_m: 0.04,
    winding: Winding::InnerDiameter {
        inner_diameter_m: 0.022,
    },
};

#[test]
fn shape_coefficients_and_dimension_modes_agree_with_the_equation() {
    // Equation 2 evaluated at 31 mm average diameter, fill ratio 9/31.
    for (shape, expected_h) in [
        (SpiralShape::Square, 8.024_755_958_811_832e-7),
        (SpiralShape::Hexagonal, 6.974_236_538_505_525e-7),
        (SpiralShape::Octagonal, 6.940_424_923_367_258e-7),
        (SpiralShape::Circular, 6.712_173_446_878_05e-7),
    ] {
        for winding in [
            EXAMPLE.winding,
            Winding::Trace {
                width_m: 0.0015,
                spacing_m: 0.001,
            },
        ] {
            let inductance = spiral_inductance_h(SpiralCoil {
                shape,
                winding,
                ..EXAMPLE
            })
            .unwrap();
            assert!((inductance / expected_h - 1.0).abs() < 1e-12, "{shape:?}");
        }
    }
}

#[test]
fn rejects_invalid_dimensions_and_non_finite_values() {
    for turns in [0.0, -1.0, 0.75, f64::INFINITY, f64::NEG_INFINITY, f64::NAN] {
        assert_eq!(
            spiral_inductance_h(SpiralCoil { turns, ..EXAMPLE }),
            Err(CoilError::InvalidTurns)
        );
    }
    for outer_diameter_m in [0.0, -1.0, f64::INFINITY, f64::NEG_INFINITY, f64::NAN] {
        assert_eq!(
            spiral_inductance_h(SpiralCoil {
                outer_diameter_m,
                ..EXAMPLE
            }),
            Err(CoilError::InvalidOuterDiameter)
        );
    }
    for inner_diameter_m in [
        0.0,
        -0.01,
        0.04,
        0.05,
        f64::INFINITY,
        f64::NEG_INFINITY,
        f64::NAN,
    ] {
        let winding = Winding::InnerDiameter { inner_diameter_m };
        assert_eq!(
            spiral_inductance_h(SpiralCoil { winding, ..EXAMPLE }),
            Err(CoilError::InvalidInnerDiameter)
        );
    }
    for (width_m, spacing_m, error) in [
        (0.0, 0.001, CoilError::InvalidTraceWidth),
        (-0.001, 0.001, CoilError::InvalidTraceWidth),
        (f64::INFINITY, 0.001, CoilError::InvalidTraceWidth),
        (f64::NEG_INFINITY, 0.001, CoilError::InvalidTraceWidth),
        (f64::NAN, 0.001, CoilError::InvalidTraceWidth),
        (0.002, 0.0, CoilError::InvalidSpacing),
        (0.002, -0.001, CoilError::InvalidSpacing),
        (0.002, f64::NAN, CoilError::InvalidSpacing),
        (0.002, f64::INFINITY, CoilError::InvalidSpacing),
        (0.002, f64::NEG_INFINITY, CoilError::InvalidSpacing),
        (0.005, 0.001, CoilError::WindingDoesNotFit),
    ] {
        let winding = Winding::Trace { width_m, spacing_m };
        assert_eq!(
            spiral_inductance_h(SpiralCoil { winding, ..EXAMPLE }),
            Err(error)
        );
    }
}

#[test]
fn exact_fit_is_rejected_but_the_adjacent_positive_opening_is_valid() {
    // Binary fractions make span = 2 * (2 * 0.125 + 1 * 0.25) exactly 1.
    let coil = SpiralCoil {
        turns: 2.0,
        outer_diameter_m: 1.0,
        winding: Winding::Trace {
            width_m: 0.125,
            spacing_m: 0.25,
        },
        ..EXAMPLE
    };
    assert_eq!(spiral_inductance_h(coil), Err(CoilError::WindingDoesNotFit));
    let outer_diameter_m = f64::from_bits(1.0_f64.to_bits() + 1);
    let trace = spiral_inductance_h(SpiralCoil {
        outer_diameter_m,
        ..coil
    })
    .unwrap();
    let inner = spiral_inductance_h(SpiralCoil {
        outer_diameter_m,
        winding: Winding::InnerDiameter {
            inner_diameter_m: outer_diameter_m - 1.0,
        },
        ..coil
    })
    .unwrap();
    assert!(trace.is_finite() && trace > 0.0);
    assert_eq!(trace, inner);
}

#[test]
fn fractional_turns_between_one_and_two_work_in_both_dimension_modes() {
    for shape in [
        SpiralShape::Square,
        SpiralShape::Hexagonal,
        SpiralShape::Octagonal,
        SpiralShape::Circular,
    ] {
        // Exact binary geometry: span = 2 * (1.5/16 + 0.5/16) = 1/4.
        let coil = SpiralCoil {
            shape,
            turns: 1.5,
            outer_diameter_m: 0.5,
            winding: Winding::Trace {
                width_m: 0.0625,
                spacing_m: 0.0625,
            },
        };
        let trace = spiral_inductance_h(coil).unwrap();
        let inner = spiral_inductance_h(SpiralCoil {
            winding: Winding::InnerDiameter {
                inner_diameter_m: 0.25,
            },
            ..coil
        })
        .unwrap();
        assert!(trace.is_finite() && trace > 0.0);
        assert_eq!(trace, inner);
    }
}

#[test]
fn rejects_a_finite_positive_geometry_whose_inductance_underflows() {
    let tiny = f64::from_bits(1);
    assert!(tiny.is_subnormal() && tiny > 0.0);
    for winding in [
        Winding::InnerDiameter {
            inner_diameter_m: tiny * 4.0,
        },
        Winding::Trace {
            width_m: tiny,
            spacing_m: 0.0,
        },
    ] {
        assert_eq!(
            spiral_inductance_h(SpiralCoil {
                turns: 1.0,
                outer_diameter_m: tiny * 8.0,
                winding,
                ..EXAMPLE
            }),
            Err(CoilError::OutOfRange)
        );
    }
}

#[test]
fn errors_explain_every_invalid_input_and_numerical_failure() {
    for (error, expected) in [
        (
            CoilError::InvalidTurns,
            "number of turns must be finite and at least one",
        ),
        (
            CoilError::InvalidOuterDiameter,
            "outer diameter must be finite and positive",
        ),
        (
            CoilError::InvalidInnerDiameter,
            "inner diameter must be finite, positive, and smaller than the outer diameter",
        ),
        (
            CoilError::InvalidTraceWidth,
            "trace width must be finite and positive",
        ),
        (
            CoilError::InvalidSpacing,
            "spacing must be finite and non-negative, and positive for multiple turns",
        ),
        (
            CoilError::WindingDoesNotFit,
            "winding must leave a positive opening inside the outer diameter",
        ),
        (
            CoilError::OutOfRange,
            "coil dimensions or inductance are outside the numerical range",
        ),
    ] {
        assert_eq!(error.to_string(), expected);
    }
}

#[test]
fn accepts_a_single_turn_without_spacing_and_rejects_unrepresentable_results() {
    let winding = Winding::Trace {
        width_m: 0.001,
        spacing_m: 0.0,
    };
    let single_turn = SpiralCoil {
        turns: 1.0,
        winding,
        ..EXAMPLE
    };
    assert!(spiral_inductance_h(single_turn).unwrap() > 0.0);
    assert_eq!(
        spiral_inductance_h(SpiralCoil {
            turns: f64::MAX,
            ..EXAMPLE
        }),
        Err(CoilError::OutOfRange)
    );
}
