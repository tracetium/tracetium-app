//! C-ABI and WebAssembly exports for Tracetium PCB calculation tools.
//!
//! This crate exposes a zero-dependency C-ABI surface over `tr-tools` so that
//! browser and host callers can invoke PCB calculators with plain numeric
//! arguments and inspect structured status codes and static UTF-8 error strings.

#![deny(unsafe_code)]

use std::cell::Cell;
use tr_tools::coil::{spiral_inductance_h, CoilError, SpiralCoil, SpiralShape, Winding};

/// Status code: calculation succeeded.
pub const STATUS_OK: u32 = 0;
/// Status code: spiral shape code is not in `0..=3`.
pub const STATUS_INVALID_SHAPE: u32 = 1;
/// Status code: number of turns is not finite or is less than 1.
pub const STATUS_INVALID_TURNS: u32 = 2;
/// Status code: outer diameter is not finite or is not positive.
pub const STATUS_INVALID_OUTER_DIAMETER: u32 = 3;
/// Status code: inner diameter is not finite, not positive, or not smaller than outer diameter.
pub const STATUS_INVALID_INNER_DIAMETER: u32 = 4;
/// Status code: trace width is not finite or is not positive.
pub const STATUS_INVALID_TRACE_WIDTH: u32 = 5;
/// Status code: trace spacing is not finite, is negative, or is zero for multiple turns.
pub const STATUS_INVALID_SPACING: u32 = 6;
/// Status code: winding radial build does not leave a positive inner opening.
pub const STATUS_WINDING_DOES_NOT_FIT: u32 = 7;
/// Status code: coil dimensions or resulting inductance are outside the numerical range.
pub const STATUS_OUT_OF_RANGE: u32 = 8;
/// Status code: internal panic caught across the native C-ABI boundary (or TLS access sentinel).
pub const STATUS_PANIC: u32 = 99;

/// Spiral shape code: square turns (`0`).
pub const SHAPE_SQUARE: u32 = 0;
/// Spiral shape code: hexagonal turns (`1`).
pub const SHAPE_HEXAGONAL: u32 = 1;
/// Spiral shape code: octagonal turns (`2`).
pub const SHAPE_OCTAGONAL: u32 = 2;
/// Spiral shape code: circular turns (`3`).
pub const SHAPE_CIRCULAR: u32 = 3;

const MSG_OK: &str = "";
const MSG_INVALID_SHAPE: &str =
    "spiral shape code must be 0 (square), 1 (hexagonal), 2 (octagonal), or 3 (circular)";
const MSG_INVALID_TURNS: &str = "number of turns must be finite and at least one";
const MSG_INVALID_OUTER_DIAMETER: &str = "outer diameter must be finite and positive";
const MSG_INVALID_INNER_DIAMETER: &str =
    "inner diameter must be finite, positive, and smaller than the outer diameter";
const MSG_INVALID_TRACE_WIDTH: &str = "trace width must be finite and positive";
const MSG_INVALID_SPACING: &str =
    "spacing must be finite and non-negative, and positive for multiple turns";
const MSG_WINDING_DOES_NOT_FIT: &str =
    "winding must leave a positive opening inside the outer diameter";
const MSG_OUT_OF_RANGE: &str = "coil dimensions or inductance are outside the numerical range";
#[cfg(any(not(target_arch = "wasm32"), test))]
const MSG_PANIC: &str = "internal panic across C-ABI boundary";

thread_local! {
    static LAST_STATE: Cell<(u32, &'static str)> = const { Cell::new((STATUS_OK, MSG_OK)) };
}

fn set_state(status: u32, message: &'static str) {
    let _ = LAST_STATE.try_with(|cell| {
        cell.set((status, message));
    });
}

fn decode_shape(shape: u32) -> Option<SpiralShape> {
    match shape {
        SHAPE_SQUARE => Some(SpiralShape::Square),
        SHAPE_HEXAGONAL => Some(SpiralShape::Hexagonal),
        SHAPE_OCTAGONAL => Some(SpiralShape::Octagonal),
        SHAPE_CIRCULAR => Some(SpiralShape::Circular),
        _ => None,
    }
}

fn coil_error_status_and_message(error: CoilError) -> (u32, &'static str) {
    match error {
        CoilError::InvalidTurns => (STATUS_INVALID_TURNS, MSG_INVALID_TURNS),
        CoilError::InvalidOuterDiameter => {
            (STATUS_INVALID_OUTER_DIAMETER, MSG_INVALID_OUTER_DIAMETER)
        }
        CoilError::InvalidInnerDiameter => {
            (STATUS_INVALID_INNER_DIAMETER, MSG_INVALID_INNER_DIAMETER)
        }
        CoilError::InvalidTraceWidth => (STATUS_INVALID_TRACE_WIDTH, MSG_INVALID_TRACE_WIDTH),
        CoilError::InvalidSpacing => (STATUS_INVALID_SPACING, MSG_INVALID_SPACING),
        CoilError::WindingDoesNotFit => (STATUS_WINDING_DOES_NOT_FIT, MSG_WINDING_DOES_NOT_FIT),
        CoilError::OutOfRange => (STATUS_OUT_OF_RANGE, MSG_OUT_OF_RANGE),
    }
}

fn eval_coil(shape: u32, turns: f64, outer_diameter_m: f64, winding: Winding) -> f64 {
    let Some(spiral_shape) = decode_shape(shape) else {
        set_state(STATUS_INVALID_SHAPE, MSG_INVALID_SHAPE);
        return f64::NAN;
    };
    match spiral_inductance_h(SpiralCoil {
        shape: spiral_shape,
        turns,
        outer_diameter_m,
        winding,
    }) {
        Ok(inductance_h) => {
            set_state(STATUS_OK, MSG_OK);
            inductance_h
        }
        Err(error) => {
            let (status, message) = coil_error_status_and_message(error);
            set_state(status, message);
            f64::NAN
        }
    }
}

/// Shared calculation boundary helper.
///
/// On native targets (`not(target_arch = "wasm32")`), catches unwinding panics across the
/// C-ABI boundary, records status `99` (`STATUS_PANIC`), and returns `f64::NAN`.
/// On `wasm32`, executes `f` directly (panics abort via the WebAssembly `unreachable` trap).
#[doc(hidden)]
pub fn run_calc_boundary<F>(f: F) -> f64
where
    F: FnOnce() -> f64 + std::panic::UnwindSafe,
{
    #[cfg(not(target_arch = "wasm32"))]
    {
        match std::panic::catch_unwind(f) {
            Ok(value) => value,
            Err(_) => {
                set_state(STATUS_PANIC, MSG_PANIC);
                f64::NAN
            }
        }
    }
    #[cfg(target_arch = "wasm32")]
    {
        f()
    }
}

/// Computes DC inductance in henries (`H`) for a planar spiral coil defined by its
/// outer diameter and inner opening diameter (both in metres).
///
/// On success, sets `tr_last_status()` to `0`, clears the last error string, and
/// returns the finite positive inductance in henries.
/// On error, sets `tr_last_status()` to a non-zero status code, updates the static
/// UTF-8 error message pointer and byte length, and returns `f64::NAN`.
#[allow(unsafe_code)]
#[no_mangle]
pub extern "C" fn tr_coil_inductance_inner_h(
    shape: u32,
    turns: f64,
    outer_diameter_m: f64,
    inner_diameter_m: f64,
) -> f64 {
    run_calc_boundary(move || {
        eval_coil(
            shape,
            turns,
            outer_diameter_m,
            Winding::InnerDiameter { inner_diameter_m },
        )
    })
}

/// Computes DC inductance in henries (`H`) for a planar spiral coil defined by its
/// outer diameter, uniform trace width, and edge-to-edge trace spacing (all in metres).
///
/// On success, sets `tr_last_status()` to `0`, clears the last error string, and
/// returns the finite positive inductance in henries.
/// On error, sets `tr_last_status()` to a non-zero status code, updates the static
/// UTF-8 error message pointer and byte length, and returns `f64::NAN`.
#[allow(unsafe_code)]
#[no_mangle]
pub extern "C" fn tr_coil_inductance_trace_h(
    shape: u32,
    turns: f64,
    outer_diameter_m: f64,
    width_m: f64,
    spacing_m: f64,
) -> f64 {
    run_calc_boundary(move || {
        eval_coil(
            shape,
            turns,
            outer_diameter_m,
            Winding::Trace { width_m, spacing_m },
        )
    })
}

/// Returns the status code (`0` = OK, non-zero = error) recorded by the most recent
/// calculation call on the current thread.
///
/// Does not mutate stored error state. If thread-local storage is inaccessible,
/// returns `99` (`STATUS_PANIC`).
#[allow(unsafe_code)]
#[no_mangle]
pub extern "C" fn tr_last_status() -> u32 {
    LAST_STATE
        .try_with(|cell| cell.get().0)
        .unwrap_or(STATUS_PANIC)
}

/// Returns a pointer to the static UTF-8 error message bytes recorded by the most
/// recent calculation call on the current thread, or null (`0`) when status is `0`
/// (or if thread-local storage is inaccessible).
///
/// The returned buffer has `'static` lifetime, is not NUL-terminated (use
/// `tr_last_error_len()` for the exact byte length), and must never be freed or
/// mutated by the caller.
#[allow(unsafe_code)]
#[no_mangle]
pub extern "C" fn tr_last_error_ptr() -> *const u8 {
    LAST_STATE
        .try_with(|cell| {
            let (status, msg) = cell.get();
            if status == STATUS_OK || msg.is_empty() {
                core::ptr::null()
            } else {
                msg.as_ptr()
            }
        })
        .unwrap_or(core::ptr::null())
}

/// Returns the byte length of the static UTF-8 error message recorded by the most
/// recent calculation call on the current thread, or `0` when status is `0`
/// (or if thread-local storage is inaccessible).
#[allow(unsafe_code)]
#[no_mangle]
pub extern "C" fn tr_last_error_len() -> usize {
    LAST_STATE
        .try_with(|cell| {
            let (status, msg) = cell.get();
            if status == STATUS_OK {
                0
            } else {
                msg.len()
            }
        })
        .unwrap_or(0)
}
