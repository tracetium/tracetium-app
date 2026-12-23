use serde::Deserialize;
use tr_tools::coil::{spiral_inductance_h, CoilError, SpiralCoil, SpiralShape, Winding};
use tr_tools_wasm::{
    tr_coil_inductance_inner_h, tr_coil_inductance_trace_h, tr_last_error_len, tr_last_error_ptr,
    tr_last_status, SHAPE_CIRCULAR, SHAPE_HEXAGONAL, SHAPE_OCTAGONAL, SHAPE_SQUARE,
    STATUS_INVALID_INNER_DIAMETER, STATUS_INVALID_OUTER_DIAMETER, STATUS_INVALID_SHAPE,
    STATUS_INVALID_SPACING, STATUS_INVALID_TRACE_WIDTH, STATUS_INVALID_TURNS, STATUS_OK,
    STATUS_OUT_OF_RANGE, STATUS_WINDING_DOES_NOT_FIT,
};
// On wasm32 `run_calc_boundary` does not catch panics (they trap), so the panic test is native only.
#[cfg(not(target_arch = "wasm32"))]
use tr_tools_wasm::{run_calc_boundary, STATUS_PANIC};

#[derive(Deserialize)]
struct Measurement {
    source_locator: String,
    shape: Shape,
    turns: f64,
    outer_diameter_m: f64,
    width_m: f64,
    spacing_m: f64,
    inner_diameter_m: f64,
    measured_h: f64,
    relative_tolerance: f64,
}

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Shape {
    Square,
    Hexagonal,
    Octagonal,
    Circular,
}

#[allow(unsafe_code)] // G6: reads the static error string through the exported C ABI
fn read_last_error_str() -> &'static str {
    let ptr = tr_last_error_ptr();
    let len = tr_last_error_len();
    if len == 0 {
        assert!(
            ptr.is_null(),
            "expected null pointer when error length is 0"
        );
        return "";
    }
    assert!(
        !ptr.is_null(),
        "expected non-null pointer when error length is {len}"
    );
    // SAFETY: `tr_last_error_ptr()` returns a pointer into a `'static` UTF-8 string
    // literal of exact byte length `tr_last_error_len()`.
    let bytes = unsafe { std::slice::from_raw_parts(ptr, len) };
    std::str::from_utf8(bytes).expect("error message must be valid UTF-8")
}

#[test]
fn abi_exports_match_coil_json_vectors_and_rust_api() {
    let measurements: Vec<Measurement> =
        serde_json::from_str(include_str!("../../tr-tools/tests/vectors/coil.json")).unwrap();
    assert!(!measurements.is_empty());

    for m in measurements {
        let (shape_code, spiral_shape) = match m.shape {
            Shape::Square => (SHAPE_SQUARE, SpiralShape::Square),
            Shape::Hexagonal => (SHAPE_HEXAGONAL, SpiralShape::Hexagonal),
            Shape::Octagonal => (SHAPE_OCTAGONAL, SpiralShape::Octagonal),
            Shape::Circular => (SHAPE_CIRCULAR, SpiralShape::Circular),
        };

        // 1. Inner-diameter mode
        let abi_inner_h =
            tr_coil_inductance_inner_h(shape_code, m.turns, m.outer_diameter_m, m.inner_diameter_m);
        assert_eq!(tr_last_status(), STATUS_OK);
        assert_eq!(tr_last_error_len(), 0);
        assert!(tr_last_error_ptr().is_null());

        let rust_inner_h = spiral_inductance_h(SpiralCoil {
            shape: spiral_shape,
            turns: m.turns,
            outer_diameter_m: m.outer_diameter_m,
            winding: Winding::InnerDiameter {
                inner_diameter_m: m.inner_diameter_m,
            },
        })
        .unwrap();
        assert_eq!(
            abi_inner_h.to_bits(),
            rust_inner_h.to_bits(),
            "{} inner-diameter mode bit mismatch",
            m.source_locator
        );
        let rel_err_inner = (abi_inner_h / m.measured_h - 1.0).abs();
        assert!(
            rel_err_inner <= m.relative_tolerance,
            "{} inner mode relative error {} > {}",
            m.source_locator,
            rel_err_inner,
            m.relative_tolerance
        );

        // 2. Trace width/spacing mode
        let abi_trace_h = tr_coil_inductance_trace_h(
            shape_code,
            m.turns,
            m.outer_diameter_m,
            m.width_m,
            m.spacing_m,
        );
        assert_eq!(tr_last_status(), STATUS_OK);
        assert_eq!(tr_last_error_len(), 0);
        assert!(tr_last_error_ptr().is_null());

        let rust_trace_h = spiral_inductance_h(SpiralCoil {
            shape: spiral_shape,
            turns: m.turns,
            outer_diameter_m: m.outer_diameter_m,
            winding: Winding::Trace {
                width_m: m.width_m,
                spacing_m: m.spacing_m,
            },
        })
        .unwrap();
        assert_eq!(
            abi_trace_h.to_bits(),
            rust_trace_h.to_bits(),
            "{} trace mode bit mismatch",
            m.source_locator
        );
        let rel_err_trace = (abi_trace_h / m.measured_h - 1.0).abs();
        assert!(
            rel_err_trace <= m.relative_tolerance,
            "{} trace mode relative error {} > {}",
            m.source_locator,
            rel_err_trace,
            m.relative_tolerance
        );
    }
}

#[test]
fn all_four_shape_codes_match_reference_equation_in_both_modes() {
    let turns = 4.0;
    let outer_diameter_m = 0.04;
    let inner_diameter_m = 0.022;
    let width_m = 0.0015;
    let spacing_m = 0.001;

    for (shape_code, spiral_shape, expected_h) in [
        (SHAPE_SQUARE, SpiralShape::Square, 8.024_755_958_811_832e-7),
        (
            SHAPE_HEXAGONAL,
            SpiralShape::Hexagonal,
            6.974_236_538_505_525e-7,
        ),
        (
            SHAPE_OCTAGONAL,
            SpiralShape::Octagonal,
            6.940_424_923_367_258e-7,
        ),
        (
            SHAPE_CIRCULAR,
            SpiralShape::Circular,
            6.712_173_446_878_05e-7,
        ),
    ] {
        let inner_h =
            tr_coil_inductance_inner_h(shape_code, turns, outer_diameter_m, inner_diameter_m);
        assert_eq!(tr_last_status(), STATUS_OK);
        assert_eq!(read_last_error_str(), "");
        assert!((inner_h / expected_h - 1.0).abs() < 1e-12);

        let trace_h =
            tr_coil_inductance_trace_h(shape_code, turns, outer_diameter_m, width_m, spacing_m);
        assert_eq!(tr_last_status(), STATUS_OK);
        assert_eq!(read_last_error_str(), "");
        assert!((trace_h / expected_h - 1.0).abs() < 1e-12);

        let direct_h = spiral_inductance_h(SpiralCoil {
            shape: spiral_shape,
            turns,
            outer_diameter_m,
            winding: Winding::InnerDiameter { inner_diameter_m },
        })
        .unwrap();
        assert_eq!(inner_h.to_bits(), direct_h.to_bits());
        assert_eq!(trace_h.to_bits(), direct_h.to_bits());
    }
}

#[test]
fn invalid_inputs_report_documented_status_codes_and_reset_on_success() {
    // Status 1: InvalidShape
    for bad_shape in [4, 99, u32::MAX] {
        let res = tr_coil_inductance_inner_h(bad_shape, 4.0, 0.04, 0.022);
        assert!(res.is_nan());
        assert_eq!(tr_last_status(), STATUS_INVALID_SHAPE);
        assert_eq!(
            read_last_error_str(),
            "spiral shape code must be 0 (square), 1 (hexagonal), 2 (octagonal), or 3 (circular)"
        );

        let res_trace = tr_coil_inductance_trace_h(bad_shape, 4.0, 0.04, 0.0015, 0.001);
        assert!(res_trace.is_nan());
        assert_eq!(tr_last_status(), STATUS_INVALID_SHAPE);
    }

    // Status 2: InvalidTurns
    for bad_turns in [0.0, 0.5, -1.0, f64::NAN, f64::INFINITY] {
        let res = tr_coil_inductance_inner_h(SHAPE_SQUARE, bad_turns, 0.04, 0.022);
        assert!(res.is_nan());
        assert_eq!(tr_last_status(), STATUS_INVALID_TURNS);
        assert_eq!(
            read_last_error_str(),
            CoilError::InvalidTurns.to_string().as_str()
        );
    }

    // Status 3: InvalidOuterDiameter
    for bad_outer in [0.0, -0.01, f64::NAN, f64::INFINITY] {
        let res = tr_coil_inductance_inner_h(SHAPE_SQUARE, 4.0, bad_outer, 0.022);
        assert!(res.is_nan());
        assert_eq!(tr_last_status(), STATUS_INVALID_OUTER_DIAMETER);
        assert_eq!(
            read_last_error_str(),
            CoilError::InvalidOuterDiameter.to_string().as_str()
        );
    }

    // Status 4: InvalidInnerDiameter
    for bad_inner in [0.0, -0.01, 0.04, 0.05, f64::NAN, f64::INFINITY] {
        let res = tr_coil_inductance_inner_h(SHAPE_SQUARE, 4.0, 0.04, bad_inner);
        assert!(res.is_nan());
        assert_eq!(tr_last_status(), STATUS_INVALID_INNER_DIAMETER);
        assert_eq!(
            read_last_error_str(),
            CoilError::InvalidInnerDiameter.to_string().as_str()
        );
    }

    // Status 5: InvalidTraceWidth
    for bad_width in [0.0, -0.001, f64::NAN, f64::INFINITY] {
        let res = tr_coil_inductance_trace_h(SHAPE_SQUARE, 4.0, 0.04, bad_width, 0.001);
        assert!(res.is_nan());
        assert_eq!(tr_last_status(), STATUS_INVALID_TRACE_WIDTH);
        assert_eq!(
            read_last_error_str(),
            CoilError::InvalidTraceWidth.to_string().as_str()
        );
    }

    // Status 6: InvalidSpacing
    for bad_spacing in [0.0, -0.001, f64::NAN, f64::INFINITY] {
        let res = tr_coil_inductance_trace_h(SHAPE_SQUARE, 4.0, 0.04, 0.0015, bad_spacing);
        assert!(res.is_nan());
        assert_eq!(tr_last_status(), STATUS_INVALID_SPACING);
        assert_eq!(
            read_last_error_str(),
            CoilError::InvalidSpacing.to_string().as_str()
        );
    }

    // Status 7: WindingDoesNotFit
    let res = tr_coil_inductance_trace_h(SHAPE_SQUARE, 4.0, 0.04, 0.005, 0.001);
    assert!(res.is_nan());
    assert_eq!(tr_last_status(), STATUS_WINDING_DOES_NOT_FIT);
    assert_eq!(
        read_last_error_str(),
        CoilError::WindingDoesNotFit.to_string().as_str()
    );

    // Status 8: OutOfRange
    let res = tr_coil_inductance_inner_h(SHAPE_SQUARE, f64::MAX, 0.04, 0.022);
    assert!(res.is_nan());
    assert_eq!(tr_last_status(), STATUS_OUT_OF_RANGE);
    assert_eq!(
        read_last_error_str(),
        CoilError::OutOfRange.to_string().as_str()
    );

    // Read-only getters preserve state across repeated reads
    assert_eq!(tr_last_status(), STATUS_OUT_OF_RANGE);
    assert_eq!(
        read_last_error_str(),
        CoilError::OutOfRange.to_string().as_str()
    );

    // Subsequent valid call resets status to 0 and clears error pointer/length
    let ok_h = tr_coil_inductance_inner_h(SHAPE_SQUARE, 4.0, 0.04, 0.022);
    assert!(ok_h.is_finite() && ok_h > 0.0);
    assert_eq!(tr_last_status(), STATUS_OK);
    assert_eq!(tr_last_error_len(), 0);
    assert!(tr_last_error_ptr().is_null());
}

#[test]
#[cfg(not(target_arch = "wasm32"))]
fn panic_across_calculation_boundary_sets_status_99_and_returns_nan() {
    // Prime with an OK call first
    let ok_h = tr_coil_inductance_inner_h(SHAPE_SQUARE, 4.0, 0.04, 0.022);
    assert!(ok_h.is_finite());
    assert_eq!(tr_last_status(), STATUS_OK);

    // Exercise the shared `run_calc_boundary` helper used by the calculation exports
    let panicked_result = run_calc_boundary(|| -> f64 {
        panic!("simulated unexpected panic inside calculation boundary");
    });
    assert!(panicked_result.is_nan());
    assert_eq!(tr_last_status(), STATUS_PANIC);
    assert_eq!(
        read_last_error_str(),
        "internal panic across C-ABI boundary"
    );

    // Subsequent valid call recovers cleanly
    let recovered_h = tr_coil_inductance_trace_h(SHAPE_SQUARE, 1.0, 0.04, 0.001, 0.0);
    assert!(recovered_h.is_finite() && recovered_h > 0.0);
    assert_eq!(tr_last_status(), STATUS_OK);
    assert_eq!(tr_last_error_len(), 0);
    assert!(tr_last_error_ptr().is_null());
}
