# `tr-tools-wasm` — C-ABI and WebAssembly Interface

`tr-tools-wasm` is a zero-dependency leaf crate exposing the pure calculation tools from `tr-tools` over a plain C-ABI (`#[no_mangle] pub extern "C"`) suitable for `wasm32-unknown-unknown` and native FFI callers.

It uses no `wasm-bindgen` and no dynamic heap allocations for error strings. All physical inputs and outputs use SI base units (metres `m` and henries `H`).

## Exported Functions

| Exported Symbol | Arguments (Types & SI Units) | Return Type & Units | Semantics |
|---|---|---|---|
| `tr_coil_inductance_inner_h` | `shape: u32`<br>`turns: f64` (dimensionless turn count, $\ge 1$)<br>`outer_diameter_m: f64` (metres, $> 0$)<br>`inner_diameter_m: f64` (metres, $0 < d_{\text{in}} < d_{\text{out}}$) | `f64` (henries, `H`) | Computes DC inductance of a single-layer planar spiral defined by its outer and inner opening diameters. On success, sets `tr_last_status() = 0`, clears the error buffer (`ptr = null`, `len = 0`), and returns finite inductance $> 0$. On error, sets a non-zero status code and static UTF-8 error slice and returns `f64::NAN`. |
| `tr_coil_inductance_trace_h` | `shape: u32`<br>`turns: f64` (dimensionless turn count, $\ge 1$)<br>`outer_diameter_m: f64` (metres, $> 0$)<br>`width_m: f64` (trace width in metres, $> 0$)<br>`spacing_m: f64` (edge-to-edge spacing in metres, $\ge 0$, and $> 0$ if `turns > 1`) | `f64` (henries, `H`) | Computes DC inductance of a single-layer planar spiral defined by its outer diameter, uniform trace width, and trace spacing ($2 \cdot (N \cdot w + (N - 1) \cdot s) < d_{\text{out}}$). Same return and error-reporting semantics as `tr_coil_inductance_inner_h`. |
| `tr_last_status` | *(none)* | `u32` | Returns the status code (`0` = OK, non-zero = error) from the most recent calculation call on the current thread. Read-only: never modifies the stored status or error slice. If thread-local storage is inaccessible, returns `99`. |
| `tr_last_error_ptr` | *(none)* | `*const u8` (`i32` offset in `wasm32` linear memory) | Returns a pointer to the static UTF-8 error message bytes for the most recent calculation call, or `null` (`0`) when `tr_last_status() == 0` (or if thread-local storage is inaccessible). |
| `tr_last_error_len` | *(none)* | `usize` (`u32` byte count in `wasm32`) | Returns the byte length of the UTF-8 error message at `tr_last_error_ptr()`, or `0` when `tr_last_status() == 0` (or if thread-local storage is inaccessible). |

## Spiral Shape Codes (`shape: u32`)

For polygonal spirals, diameters are measured across opposite flats. The outer diameter includes the outermost trace.

| Code (`u32`) | Constant | `tr_tools::coil::SpiralShape` | Current-Sheet Coefficients $(c_1, c_2, c_3, c_4)$ |
|---|---|---|---|
| `0` | `SHAPE_SQUARE` | `SpiralShape::Square` | $(1.27,\; 2.07,\; 0.18,\; 0.13)$ |
| `1` | `SHAPE_HEXAGONAL` | `SpiralShape::Hexagonal` | $(1.09,\; 2.23,\; 0.00,\; 0.17)$ |
| `2` | `SHAPE_OCTAGONAL` | `SpiralShape::Octagonal` | $(1.07,\; 2.29,\; 0.00,\; 0.19)$ |
| `3` | `SHAPE_CIRCULAR` | `SpiralShape::Circular` | $(1.00,\; 2.46,\; 0.00,\; 0.20)$ |
| Any other `u32` | — | Invalid | Fails immediately with status `1` (`STATUS_INVALID_SHAPE`) and returns `NaN`. |

## Status Codes (`tr_last_status() -> u32`) and Error Messages

| Status (`u32`) | Constant | Source Condition | Exact Static UTF-8 Error Message (`tr_last_error_ptr` / `tr_last_error_len`) |
|---|---|---|---|
| `0` | `STATUS_OK` | Valid inputs and finite positive inductance | *(empty: `tr_last_error_ptr() == null`, `tr_last_error_len() == 0`)* |
| `1` | `STATUS_INVALID_SHAPE` | `shape > 3` | `"spiral shape code must be 0 (square), 1 (hexagonal), 2 (octagonal), or 3 (circular)"` |
| `2` | `STATUS_INVALID_TURNS` | `CoilError::InvalidTurns` (`!turns.is_finite() \|\| turns < 1.0`) | `"number of turns must be finite and at least one"` |
| `3` | `STATUS_INVALID_OUTER_DIAMETER` | `CoilError::InvalidOuterDiameter` (`!outer_diameter_m.is_finite() \|\| outer_diameter_m <= 0.0`) | `"outer diameter must be finite and positive"` |
| `4` | `STATUS_INVALID_INNER_DIAMETER` | `CoilError::InvalidInnerDiameter` (`!inner_diameter_m.is_finite() \|\| inner_diameter_m <= 0.0 \|\| inner_diameter_m >= outer_diameter_m`) | `"inner diameter must be finite, positive, and smaller than the outer diameter"` |
| `5` | `STATUS_INVALID_TRACE_WIDTH` | `CoilError::InvalidTraceWidth` (`!width_m.is_finite() \|\| width_m <= 0.0`) | `"trace width must be finite and positive"` |
| `6` | `STATUS_INVALID_SPACING` | `CoilError::InvalidSpacing` (`!spacing_m.is_finite() \|\| spacing_m < 0.0 \|\| (turns > 1.0 && spacing_m == 0.0)`) | `"spacing must be finite and non-negative, and positive for multiple turns"` |
| `7` | `STATUS_WINDING_DOES_NOT_FIT` | `CoilError::WindingDoesNotFit` (`2.0 * (turns * width_m + (turns - 1.0) * spacing_m) >= outer_diameter_m`) | `"winding must leave a positive opening inside the outer diameter"` |
| `8` | `STATUS_OUT_OF_RANGE` | `CoilError::OutOfRange` (`!inductance.is_finite() \|\| inductance <= 0.0`) | `"coil dimensions or inductance are outside the numerical range"` |
| `99` | `STATUS_PANIC` | Unwinding panic caught across the native C-ABI boundary (or TLS access failure sentinel) | `"internal panic across C-ABI boundary"` |

## Memory, Lifetime, and Panic Rules

1. **Static error buffers**: Every error message is a compile-time `&'static str` stored in read-only data (`.rodata` / WebAssembly data section). Callers read `tr_last_error_len()` bytes starting at `tr_last_error_ptr()` (for example, `new TextDecoder().decode(new Uint8Array(memory.buffer, ptr, len))` in JavaScript) and must **never** free or mutate the buffer. Strings are UTF-8 slices without a trailing NUL byte.
2. **State reset**: Every call to `tr_coil_inductance_inner_h` or `tr_coil_inductance_trace_h` overwrites the thread-local status and error message. A successful call after an error resets `tr_last_status()` to `0`, `tr_last_error_ptr()` to `null` (`0`), and `tr_last_error_len()` to `0`.
3. **Read-only getters**: `tr_last_status()`, `tr_last_error_ptr()`, and `tr_last_error_len()` read thread-local state via `try_with` and never clear or overwrite it.
4. **Panic boundary**:
   - On native targets (`not(target_arch = "wasm32")`), both calculation exports run inside `run_calc_boundary` (`std::panic::catch_unwind`), catching any unwinding panic before it crosses `extern "C"`, setting status `99` (`STATUS_PANIC`), and returning `f64::NAN`.
   - On `wasm32-unknown-unknown`, Rust compiles with `panic = "abort"` (WebAssembly `unreachable` trap; status `99` is not produced by wasm traps), and `spiral_inductance_h` performs total floating-point arithmetic without panicking paths.
