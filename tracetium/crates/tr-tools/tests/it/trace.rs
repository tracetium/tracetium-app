use serde::Deserialize;
use tr_tools::trace::{
    copper_resistivity_ohm_m, copper_weight_oz_to_thickness_m, trace_current_for_temp_rise_a,
    trace_dc_metrics, trace_dc_resistance_ohm, trace_temp_rise_for_current_c, CopperThickness,
    TraceError, TraceGeometry, TraceLayer, ABSOLUTE_ZERO_C, COPPER_RESISTIVITY_20C_OHM_M,
    METRES_PER_OZ_PER_SQ_FT,
};

#[derive(Deserialize)]
struct TraceVectorFile {
    dc_resistance_vectors: Vec<DcResistanceVector>,
    ipc2221_current_vectors: Vec<Ipc2221CurrentVector>,
}

#[derive(Deserialize)]
struct DcResistanceVector {
    id: String,
    source: String,
    length_m: f64,
    width_m: f64,
    thickness_m: Option<f64>,
    weight_oz_per_ft2: Option<f64>,
    temperature_c: f64,
    current_a: f64,
    expected_resistance_ohm: f64,
    expected_voltage_drop_v: f64,
    expected_power_w: f64,
    relative_tolerance: f64,
}

#[derive(Deserialize)]
struct Ipc2221CurrentVector {
    id: String,
    source: String,
    width_m: f64,
    thickness_m: Option<f64>,
    weight_oz_per_ft2: Option<f64>,
    layer: LayerKind,
    temp_rise_c: f64,
    expected_current_a: f64,
    role: CurrentRole,
    half_division_a: Option<f64>,
    relative_tolerance: f64,
    tolerance_reason: String,
}

/// Where the expected current of a vector comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
enum CurrentRole {
    /// Read from the published chart; the tolerance is half a grid division.
    ChartReading,
    /// Calculated from a chart reading, so not an independent reference.
    Derived,
    /// The published formula evaluated by hand; checks arithmetic only.
    Formula,
}

#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(rename_all = "snake_case")]
enum LayerKind {
    External,
    Internal,
}

fn resolve_thickness(thickness_m: Option<f64>, weight_oz_per_ft2: Option<f64>) -> CopperThickness {
    match (thickness_m, weight_oz_per_ft2) {
        (Some(m), None) => CopperThickness::Metres(m),
        (None, Some(oz)) => CopperThickness::WeightOzPerSqFt(oz),
        _ => panic!("vector must specify either thickness_m or weight_oz_per_ft2"),
    }
}

// Published copper resistivity and wire table values:
// NBS Handbook 100 (1966), https://archive.org/details/copperwiretables100unit
// Published IPC-2221 Section 6.2 empirical current-capacity formula (I = k * dT^0.44 * A^0.725,
// k = 0.048 external / 0.024 internal) and Figure 6-4 chart reproductions:
// - Standard Clarity, https://standardclarity.com/standards/ipc-2221/
// - Sierra Circuits, https://www.protoexpress.com/blog/ipc-2221-circuit-board-design/
// - Brooks & Adam (2015), Appendix 1 & 2, https://www.mathscinotes.com/wp-content/uploads/2016/06/pcbtempr.pdf
#[test]
fn agrees_with_published_trace_vectors() {
    let vectors: TraceVectorFile =
        serde_json::from_str(include_str!("../vectors/trace.json")).unwrap();
    assert!(!vectors.dc_resistance_vectors.is_empty());
    assert!(!vectors.ipc2221_current_vectors.is_empty());

    for vector in vectors.dc_resistance_vectors {
        assert!(!vector.source.is_empty(), "{}", vector.id);
        let thickness = resolve_thickness(vector.thickness_m, vector.weight_oz_per_ft2);
        let geometry = TraceGeometry {
            length_m: vector.length_m,
            width_m: vector.width_m,
            thickness,
        };
        let resistance = trace_dc_resistance_ohm(geometry, vector.temperature_c).unwrap();
        let metrics = trace_dc_metrics(geometry, vector.temperature_c, vector.current_a).unwrap();

        assert_eq!(resistance, metrics.resistance_ohm, "{}", vector.id);
        let r_err = (metrics.resistance_ohm / vector.expected_resistance_ohm - 1.0).abs();
        assert!(
            r_err <= vector.relative_tolerance,
            "{}: resistance {:e} vs {:e} (err {:e} > {:e})",
            vector.id,
            metrics.resistance_ohm,
            vector.expected_resistance_ohm,
            r_err,
            vector.relative_tolerance
        );

        let v_err = (metrics.voltage_drop_v / vector.expected_voltage_drop_v - 1.0).abs();
        assert!(
            v_err <= vector.relative_tolerance,
            "{}: voltage_drop {:e} vs {:e}",
            vector.id,
            metrics.voltage_drop_v,
            vector.expected_voltage_drop_v
        );

        let p_err = (metrics.power_w / vector.expected_power_w - 1.0).abs();
        assert!(
            p_err <= vector.relative_tolerance,
            "{}: power {:e} vs {:e}",
            vector.id,
            metrics.power_w,
            vector.expected_power_w
        );
    }

    for vector in vectors.ipc2221_current_vectors {
        assert!(!vector.source.is_empty(), "{}", vector.id);
        let thickness = resolve_thickness(vector.thickness_m, vector.weight_oz_per_ft2);
        let layer = match vector.layer {
            LayerKind::External => TraceLayer::External,
            LayerKind::Internal => TraceLayer::Internal,
        };
        let current_a =
            trace_current_for_temp_rise_a(vector.width_m, thickness, layer, vector.temp_rise_c)
                .unwrap();
        let i_err = (current_a / vector.expected_current_a - 1.0).abs();
        assert!(
            i_err <= vector.relative_tolerance,
            "{}: current {:e} vs {:e} (err {:e} > {:e})",
            vector.id,
            current_a,
            vector.expected_current_a,
            i_err,
            vector.relative_tolerance
        );

        let inverted_rise_c =
            trace_temp_rise_for_current_c(vector.width_m, thickness, layer, current_a).unwrap();
        let dt_err = (inverted_rise_c / vector.temp_rise_c - 1.0).abs();
        assert!(
            dt_err < 1e-12,
            "{}: inverse temp rise {:e} vs {:e}",
            vector.id,
            inverted_rise_c,
            vector.temp_rise_c
        );
    }
}

#[test]
fn chart_tolerances_follow_from_the_grid_of_the_chart() {
    let vectors: TraceVectorFile =
        serde_json::from_str(include_str!("../vectors/trace.json")).unwrap();
    assert!(vectors
        .ipc2221_current_vectors
        .iter()
        .any(|v| v.role == CurrentRole::ChartReading));
    for v in vectors.ipc2221_current_vectors {
        assert!(!v.tolerance_reason.is_empty(), "{}", v.id);
        match (v.role, v.half_division_a) {
            (CurrentRole::ChartReading | CurrentRole::Derived, Some(half_division_a)) => {
                let derived = half_division_a / v.expected_current_a;
                // The vectors state the tolerance rounded to four decimals.
                assert!(
                    (v.relative_tolerance - derived).abs() <= 0.5e-4 + 1e-12,
                    "{}: tolerance {} vs half a grid division {derived}",
                    v.id,
                    v.relative_tolerance
                );
            }
            (CurrentRole::Formula, None) => assert_eq!(v.relative_tolerance, 1e-12, "{}", v.id),
            (role, half_division_a) => {
                panic!(
                    "{}: {role:?} vector with half division {half_division_a:?}",
                    v.id
                )
            }
        }
    }
}

#[test]
fn copper_weight_and_resistivity_conversions_match_nbs_handbook_100() {
    // 1 oz/ft^2 = 28.349523125 g / 0.09290304 m^2 at 8.89 g/cm^3 -> 34.3252785... um
    let one_oz_m = copper_weight_oz_to_thickness_m(1.0).unwrap();
    assert_eq!(one_oz_m, METRES_PER_OZ_PER_SQ_FT);
    assert!((one_oz_m - 34.325_278_5e-6).abs() < 1e-12);

    // Direct metres and WeightOzPerSqFt agree identically.
    let trace_oz = TraceGeometry {
        length_m: 0.05,
        width_m: 0.0005,
        thickness: CopperThickness::WeightOzPerSqFt(1.5),
    };
    let trace_m = TraceGeometry {
        thickness: CopperThickness::Metres(1.5 * METRES_PER_OZ_PER_SQ_FT),
        ..trace_oz
    };
    assert_eq!(
        trace_dc_resistance_ohm(trace_oz, 45.0).unwrap(),
        trace_dc_resistance_ohm(trace_m, 45.0).unwrap()
    );

    assert_eq!(
        copper_resistivity_ohm_m(20.0).unwrap(),
        COPPER_RESISTIVITY_20C_OHM_M
    );
    // Zero current is allowed for DC metrics and gives 0 V drop and 0 W power.
    let zero_current = trace_dc_metrics(trace_oz, 20.0, 0.0).unwrap();
    assert!(zero_current.resistance_ohm > 0.0);
    assert_eq!(zero_current.voltage_drop_v, 0.0);
    assert_eq!(zero_current.power_w, 0.0);
}

#[test]
fn ipc2221_external_is_twice_internal_and_roundtrips_inverse() {
    let width_m = 0.0015;
    let thickness = CopperThickness::Metres(35e-6);
    for temp_rise_c in [5.0, 10.0, 25.0, 60.0] {
        let ext_a =
            trace_current_for_temp_rise_a(width_m, thickness, TraceLayer::External, temp_rise_c)
                .unwrap();
        let int_a =
            trace_current_for_temp_rise_a(width_m, thickness, TraceLayer::Internal, temp_rise_c)
                .unwrap();
        assert!((ext_a / int_a - 2.0).abs() < 1e-14);

        let ext_dt =
            trace_temp_rise_for_current_c(width_m, thickness, TraceLayer::External, ext_a).unwrap();
        let int_dt =
            trace_temp_rise_for_current_c(width_m, thickness, TraceLayer::Internal, int_a).unwrap();
        assert!((ext_dt / temp_rise_c - 1.0).abs() < 1e-12);
        assert!((int_dt / temp_rise_c - 1.0).abs() < 1e-12);
    }
}

#[test]
fn rejects_non_positive_non_finite_and_overflowing_inputs() {
    let valid_trace = TraceGeometry {
        length_m: 0.1,
        width_m: 0.001,
        thickness: CopperThickness::Metres(35e-6),
    };

    for bad in [0.0, -1.0, f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        assert_eq!(
            trace_dc_resistance_ohm(
                TraceGeometry {
                    length_m: bad,
                    ..valid_trace
                },
                20.0
            ),
            Err(TraceError::InvalidLength)
        );
        assert_eq!(
            trace_dc_resistance_ohm(
                TraceGeometry {
                    width_m: bad,
                    ..valid_trace
                },
                20.0
            ),
            Err(TraceError::InvalidWidth)
        );
        assert_eq!(
            trace_dc_resistance_ohm(
                TraceGeometry {
                    thickness: CopperThickness::Metres(bad),
                    ..valid_trace
                },
                20.0
            ),
            Err(TraceError::InvalidThickness)
        );
        assert_eq!(
            trace_dc_resistance_ohm(
                TraceGeometry {
                    thickness: CopperThickness::WeightOzPerSqFt(bad),
                    ..valid_trace
                },
                20.0
            ),
            Err(TraceError::InvalidCopperWeight)
        );
        assert_eq!(
            copper_weight_oz_to_thickness_m(bad),
            Err(TraceError::InvalidCopperWeight)
        );
        assert_eq!(
            trace_current_for_temp_rise_a(bad, valid_trace.thickness, TraceLayer::External, 10.0),
            Err(TraceError::InvalidWidth)
        );
        assert_eq!(
            trace_current_for_temp_rise_a(
                valid_trace.width_m,
                CopperThickness::Metres(bad),
                TraceLayer::External,
                10.0
            ),
            Err(TraceError::InvalidThickness)
        );
        assert_eq!(
            trace_current_for_temp_rise_a(
                valid_trace.width_m,
                valid_trace.thickness,
                TraceLayer::External,
                bad
            ),
            Err(TraceError::InvalidTemperatureRise)
        );
        assert_eq!(
            trace_temp_rise_for_current_c(
                valid_trace.width_m,
                valid_trace.thickness,
                TraceLayer::External,
                bad
            ),
            Err(TraceError::InvalidCurrent)
        );
    }

    for bad_current in [-0.1, f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        assert_eq!(
            trace_dc_metrics(valid_trace, 20.0, bad_current),
            Err(TraceError::InvalidCurrent)
        );
    }

    for bad_temp in [
        ABSOLUTE_ZERO_C,
        -250.0,
        -300.0,
        f64::NAN,
        f64::INFINITY,
        f64::NEG_INFINITY,
    ] {
        assert_eq!(
            copper_resistivity_ohm_m(bad_temp),
            Err(TraceError::InvalidTemperature)
        );
        assert_eq!(
            trace_dc_resistance_ohm(valid_trace, bad_temp),
            Err(TraceError::InvalidTemperature)
        );
    }

    // Numerical overflow / underflow cases -> OutOfRange
    assert_eq!(
        trace_dc_metrics(valid_trace, 20.0, f64::MAX),
        Err(TraceError::OutOfRange)
    );
    assert_eq!(
        trace_dc_resistance_ohm(
            TraceGeometry {
                width_m: f64::MAX,
                thickness: CopperThickness::Metres(f64::MAX),
                ..valid_trace
            },
            20.0
        ),
        Err(TraceError::OutOfRange)
    );
    assert_eq!(
        trace_current_for_temp_rise_a(
            f64::MAX,
            CopperThickness::Metres(1.0),
            TraceLayer::External,
            10.0
        ),
        Err(TraceError::OutOfRange)
    );
    assert_eq!(
        trace_temp_rise_for_current_c(
            valid_trace.width_m,
            valid_trace.thickness,
            TraceLayer::External,
            f64::MAX
        ),
        Err(TraceError::OutOfRange)
    );

    // Ensure Display messages for all error variants are non-empty.
    for err in [
        TraceError::InvalidLength,
        TraceError::InvalidWidth,
        TraceError::InvalidThickness,
        TraceError::InvalidCopperWeight,
        TraceError::InvalidTemperature,
        TraceError::InvalidCurrent,
        TraceError::InvalidTemperatureRise,
        TraceError::OutOfRange,
    ] {
        assert!(!err.to_string().is_empty());
    }
}
