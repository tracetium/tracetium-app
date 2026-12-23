//! DC resistance, voltage drop, dissipated power, and empirical temperature-rise
//! current capacity of a rectangular copper PCB trace.
//!
//! # Sources and Accuracy Claims
//!
//! - **Copper resistivity, temperature coefficient, and density (100% IACS):**
//!   National Bureau of Standards (now NIST), *Copper Wire Tables*, NBS Handbook 100
//!   (superseding NBS Circular 31), 1966, Sections 2 and 3
//!   (<https://archive.org/details/copperwiretables100unit>), matching IEC 60028
//!   (*International standard of resistance for copper*).
//!   At the reference temperature $T_0 = 20\,^\circ\text{C}$:
//!   - Volume resistivity $\rho_{20} = 1.7241 \times 10^{-8}\ \Omega\cdot\text{m}$
//!     ($0.017241\ \Omega\cdot\text{mm}^2/\text{m}$).
//!   - Constant-mass temperature coefficient of resistance
//!     $\alpha_{20} = 0.00393\ ^\circ\text{C}^{-1}$, valid over the linear operating
//!     range where thermal expansion and resistivity remain proportional to temperature.
//!   - Standard density at $20\,^\circ\text{C}$ is $8.89\ \text{g/cm}^3$ ($8890\ \text{kg/m}^3$).
//!     Converting $1\ \text{oz/ft}^2$ ($28.349523125\ \text{g}$ over $0.09290304\ \text{m}^2$,
//!     i.e. $0.305151727\ \text{kg/m}^2$) by this density gives
//!     $3.43252786 \times 10^{-5}\ \text{m}$ ($34.33\ \mu\text{m}$, or $1.3514\ \text{mil}$);
//!     nominal IPC PCB foil tables commonly round $1\ \text{oz/ft}^2$ to $1.378\ \text{mil}$
//!     ($35\ \mu\text{m}$). Actual electroplated or rolled PCB foil resistivity and thickness
//!     vary with manufacturing tolerances by roughly $\pm 5\%$ to $\pm 10\%$.
//! - **Empirical current vs. temperature-rise chart fit (IPC-2221 / IPC-D-275 / MIL-STD-275E):**
//!   - Formula and constants ($k = 0.048$ external, $k = 0.024$ internal, $b = 0.44$, $c = 0.725$):
//!     IPC-2221 / IPC-2221A Section 6.2 (Figure 6-4), documented in Standard Clarity,
//!     *"IPC-2221 — Generic Standard on Printed Board Design (Trace-current formula)"*
//!     (<https://standardclarity.com/standards/ipc-2221/>) and Sierra Circuits,
//!     *"IPC-2221: Circuit Board Design — Physical dimensions of PCB trace"*
//!     (<https://www.protoexpress.com/blog/ipc-2221-circuit-board-design/>).
//!   - Published chart reproductions (MIL-STD-275E Figure 4a and IPC-2221 Figure 6-4 External
//!     Conductors), 2:1 internal-layer derating history, and comparison against IPC-2152:
//!     Douglas G. Brooks and Johannes Adam, *"Trace Currents and Temperatures Revisited"*,
//!     UltraCAD Design / ADAM Research, April 2015, Section 1 (pp. 1–2), Note 3 (p. 34),
//!     Appendix 1 (p. 36), and Appendix 2 (pp. 38–39)
//!     (<https://www.mathscinotes.com/wp-content/uploads/2016/06/pcbtempr.pdf>), and
//!     Douglas G. Brooks and Johannes Adam, *"PCB Trace Current/Temperature Relationships
//!     and their Dependencies"*, Signal Integrity Journal, October 8, 2019
//!     (<https://www.signalintegrityjournal.com/articles/1406-pcb-trace-currenttemperature-relationships-and-their-dependencies>).
//!
//!   The widely published power-law curve fit to the older IPC-2221 Figure 6-4 / IPC-D-275 charts is:
//!   $$I = k \cdot (\Delta T)^{0.44} \cdot A_{\text{mil}^2}^{0.725}$$
//!   where $I$ is current in amperes, $\Delta T$ is temperature rise above ambient in
//!   $^\circ\text{C}$, $A_{\text{mil}^2}$ is trace cross-sectional area in square mils
//!   ($1\ \text{mil} = 2.54 \times 10^{-5}\ \text{m}$), $k = 0.048$ for external (outer)
//!   layers, and $k = 0.024$ for internal (inner) layers (derived by a factor-of-2 derating
//!   of the external chart).
//!   **Accuracy disclaimer:** This equation is a conservative empirical chart fit to the
//!   legacy IPC-2221 Figure 6-4 / MIL-STD-275E / NBS Report 4283 isolated-board curves
//!   (fitted for $\Delta T$ between $10\,^\circ\text{C}$ and $100\,^\circ\text{C}$ and trace
//!   cross-sections up to roughly $700\ \text{mil}^2$ / widths up to $400\ \text{mil}$),
//!   **not** the newer IPC-2152 standard's method. As Brooks and Adam report, actual trace
//!   temperature rise depends strongly on board thickness, dielectric thermal conductivity,
//!   copper planes, parallel heat-generating traces, and airflow, so real temperatures can
//!   deviate substantially from the isolated chart fit. The fit does not follow the chart exactly either: for an
//!   external trace of $200\ \text{mil}^2$ at $30\,^\circ\text{C}$ it gives 9.99 A, 6.7% below the 10.7 A read from the
//!   chart in Brooks and Adam (2015), Appendix 2, p. 38.

use std::{error::Error, fmt};

/// Volume resistivity of 100% IACS standard annealed copper at 20 °C, in ohm-metres ($\Omega\cdot\text{m}$).
///
/// Source: NBS Handbook 100 (*Copper Wire Tables*, 1966, <https://archive.org/details/copperwiretables100unit>).
pub const COPPER_RESISTIVITY_20C_OHM_M: f64 = 1.7241e-8;

/// Temperature coefficient of resistance of 100% IACS standard annealed copper at 20 °C, in $\text{°C}^{-1}$.
///
/// Source: NBS Handbook 100 (*Copper Wire Tables*, 1966, <https://archive.org/details/copperwiretables100unit>).
pub const COPPER_TEMP_COEFF_20C_PER_C: f64 = 0.00393;

/// Reference temperature for [`COPPER_RESISTIVITY_20C_OHM_M`] and [`COPPER_TEMP_COEFF_20C_PER_C`], in °C.
pub const REFERENCE_TEMPERATURE_C: f64 = 20.0;

/// Minimum temperature (absolute zero in °C) accepted for copper resistivity evaluation.
pub const ABSOLUTE_ZERO_C: f64 = -273.15;

/// Exact conversion factor from 1 avoirdupois ounce per square foot ($\text{oz/ft}^2$) to metres
/// using the 100% IACS standard copper density of $8.89\ \text{g/cm}^3$ ($8890\ \text{kg/m}^3$)
/// from NBS Handbook 100 (<https://archive.org/details/copperwiretables100unit>):
/// $(0.028349523125\ \text{kg} / 0.09290304\ \text{m}^2) / 8890\ \text{kg/m}^3 \approx 34.3252786\ \mu\text{m}$.
pub const METRES_PER_OZ_PER_SQ_FT: f64 = (0.028_349_523_125 / 0.092_903_04) / 8890.0;

/// Exact length of one thousandth of an inch ($1\ \text{mil}$) in metres.
pub const METRES_PER_MIL: f64 = 2.54e-5;

/// Empirical constant $k$ for external (outer) PCB layers in the legacy IPC-2221 chart fit.
pub const IPC2221_K_EXTERNAL: f64 = 0.048;

/// Empirical constant $k$ for internal (inner) PCB layers in the legacy IPC-2221 chart fit.
pub const IPC2221_K_INTERNAL: f64 = 0.024;

/// Empirical exponent $b$ on temperature rise $\Delta T$ ($^\circ\text{C}$) in the legacy IPC-2221 chart fit.
pub const IPC2221_TEMP_RISE_EXPONENT: f64 = 0.44;

/// Empirical exponent $c$ on cross-sectional area $A$ ($\text{mil}^2$) in the legacy IPC-2221 chart fit.
pub const IPC2221_AREA_EXPONENT: f64 = 0.725;

/// Placement of a trace within the PCB stackup for empirical current-capacity estimation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TraceLayer {
    /// Surface layer exposed to ambient air ($k = 0.048$ in the IPC-2221 chart fit).
    External,
    /// Buried layer enclosed in dielectric ($k = 0.024$ in the IPC-2221 chart fit).
    Internal,
}

impl TraceLayer {
    const fn ipc2221_k(self) -> f64 {
        match self {
            Self::External => IPC2221_K_EXTERNAL,
            Self::Internal => IPC2221_K_INTERNAL,
        }
    }
}

/// How the copper thickness of a trace is specified.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum CopperThickness {
    /// Physical thickness in metres.
    Metres(f64),
    /// Nominal copper weight in ounces per square foot ($\text{oz/ft}^2$), converted via
    /// [`copper_weight_oz_to_thickness_m`].
    WeightOzPerSqFt(f64),
}

impl CopperThickness {
    /// Resolves the copper thickness in metres.
    ///
    /// # Errors
    ///
    /// Returns [`TraceError::InvalidThickness`] or [`TraceError::InvalidCopperWeight`] when the
    /// value is non-finite or not positive, or [`TraceError::OutOfRange`] on overflow.
    pub fn to_metres(self) -> Result<f64, TraceError> {
        match self {
            Self::Metres(thickness_m) => {
                if !thickness_m.is_finite() || thickness_m <= 0.0 {
                    return Err(TraceError::InvalidThickness);
                }
                Ok(thickness_m)
            }
            Self::WeightOzPerSqFt(weight_oz) => copper_weight_oz_to_thickness_m(weight_oz),
        }
    }
}

/// Geometry of a uniform rectangular PCB trace.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TraceGeometry {
    /// Trace length in metres.
    pub length_m: f64,
    /// Trace width in metres.
    pub width_m: f64,
    /// Trace copper thickness (either direct metres or copper weight in $\text{oz/ft}^2$).
    pub thickness: CopperThickness,
}

/// DC electrical performance of a trace at a given operating temperature and current.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TraceDcMetrics {
    /// Cross-sectional area $W \times T$ in square metres ($\text{m}^2$).
    pub area_m2: f64,
    /// Copper resistivity $\rho(T)$ at the operating temperature in ohm-metres ($\Omega\cdot\text{m}$).
    pub resistivity_ohm_m: f64,
    /// Total DC resistance $R = \rho(T) \cdot L / A$ in ohms ($\Omega$).
    pub resistance_ohm: f64,
    /// DC voltage drop $V = I \cdot R$ in volts ($\text{V}$).
    pub voltage_drop_v: f64,
    /// Dissipated DC power $P = I^2 \cdot R$ in watts ($\text{W}$).
    pub power_w: f64,
}

/// An invalid input dimension, operating parameter, or numerical overflow.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TraceError {
    InvalidLength,
    InvalidWidth,
    InvalidThickness,
    InvalidCopperWeight,
    InvalidTemperature,
    InvalidCurrent,
    InvalidTemperatureRise,
    OutOfRange,
}

impl fmt::Display for TraceError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::InvalidLength => "trace length must be finite and positive",
            Self::InvalidWidth => "trace width must be finite and positive",
            Self::InvalidThickness => "trace thickness must be finite and positive",
            Self::InvalidCopperWeight => "copper weight must be finite and positive",
            Self::InvalidTemperature => {
                "temperature must be finite and stay within the positive resistivity range"
            }
            Self::InvalidCurrent => {
                "current must be finite and positive (or non-negative for DC drop)"
            }
            Self::InvalidTemperatureRise => "temperature rise must be finite and positive",
            Self::OutOfRange => "trace dimensions or result are outside the numerical range",
        })
    }
}

impl Error for TraceError {}

/// Converts copper weight in avoirdupois ounces per square foot ($\text{oz/ft}^2$) to physical
/// thickness in metres using the standard 100% IACS copper density of $8.89\ \text{g/cm}^3$
/// (NBS Handbook 100, <https://archive.org/details/copperwiretables100unit>).
///
/// One $\text{oz/ft}^2$ equals [`METRES_PER_OZ_PER_SQ_FT`] ($\approx 34.3253\ \mu\text{m}$).
///
/// # Errors
///
/// Returns [`TraceError::InvalidCopperWeight`] if `weight_oz_per_ft2` is not finite or not positive,
/// or [`TraceError::OutOfRange`] if the converted thickness overflows.
pub fn copper_weight_oz_to_thickness_m(weight_oz_per_ft2: f64) -> Result<f64, TraceError> {
    if !weight_oz_per_ft2.is_finite() || weight_oz_per_ft2 <= 0.0 {
        return Err(TraceError::InvalidCopperWeight);
    }
    let thickness_m = weight_oz_per_ft2 * METRES_PER_OZ_PER_SQ_FT;
    if !thickness_m.is_finite() || thickness_m <= 0.0 {
        return Err(TraceError::OutOfRange);
    }
    Ok(thickness_m)
}

/// Evaluates the volume resistivity of standard annealed copper (100% IACS) in $\Omega\cdot\text{m}$
/// at `temperature_c` ($^\circ\text{C}$) using the linear temperature relation from NBS Handbook 100
/// (<https://archive.org/details/copperwiretables100unit>):
///
/// $$\rho(T) = \rho_{20} \cdot \bigl(1 + \alpha_{20} \cdot (T - 20\,^\circ\text{C})\bigr)$$
///
/// # Errors
///
/// Returns [`TraceError::InvalidTemperature`] if `temperature_c` is not finite, is at or below
/// [`ABSOLUTE_ZERO_C`] ($-273.15\,^\circ\text{C}$), or makes the linear resistivity factor non-positive
/// ($T \le 20 - 1 / \alpha_{20} \approx -234.45\,^\circ\text{C}$).
pub fn copper_resistivity_ohm_m(temperature_c: f64) -> Result<f64, TraceError> {
    if !temperature_c.is_finite() || temperature_c <= ABSOLUTE_ZERO_C {
        return Err(TraceError::InvalidTemperature);
    }
    let factor = 1.0 + COPPER_TEMP_COEFF_20C_PER_C * (temperature_c - REFERENCE_TEMPERATURE_C);
    if !factor.is_finite() || factor <= 0.0 {
        return Err(TraceError::InvalidTemperature);
    }
    let rho = COPPER_RESISTIVITY_20C_OHM_M * factor;
    if !rho.is_finite() || rho <= 0.0 {
        return Err(TraceError::OutOfRange);
    }
    Ok(rho)
}

fn validate_cross_section_m2(width_m: f64, thickness: CopperThickness) -> Result<f64, TraceError> {
    if !width_m.is_finite() || width_m <= 0.0 {
        return Err(TraceError::InvalidWidth);
    }
    let thickness_m = thickness.to_metres()?;
    let area_m2 = width_m * thickness_m;
    if !area_m2.is_finite() || area_m2 <= 0.0 {
        return Err(TraceError::OutOfRange);
    }
    Ok(area_m2)
}

/// Computes the DC resistance in ohms ($\Omega$) of a uniform rectangular copper trace at
/// `temperature_c` ($^\circ\text{C}$):
///
/// $$R(T) = \frac{\rho(T) \cdot L}{W \cdot t}$$
///
/// Uses the 100% IACS standard annealed copper resistivity and temperature coefficient from
/// NBS Handbook 100 (<https://archive.org/details/copperwiretables100unit>).
///
/// # Errors
///
/// Returns a [`TraceError`] if any dimension is non-finite or non-positive, if `temperature_c`
/// is invalid, or if the computed area or resistance is outside the representable positive range.
pub fn trace_dc_resistance_ohm(
    trace: TraceGeometry,
    temperature_c: f64,
) -> Result<f64, TraceError> {
    Ok(trace_dc_metrics(trace, temperature_c, 0.0)?.resistance_ohm)
}

/// Computes the DC cross-sectional area, resistivity, resistance, voltage drop ($V = I \cdot R$),
/// and dissipated power ($P = I^2 \cdot R$) for a rectangular copper trace carrying `current_a`
/// amperes at `temperature_c` ($^\circ\text{C}$).
///
/// Zero current (`current_a == 0.0`) is accepted and yields zero voltage drop and power; negative
/// or non-finite currents are rejected.
///
/// # Errors
///
/// Returns a [`TraceError`] if any dimension or parameter is invalid or overflows.
pub fn trace_dc_metrics(
    trace: TraceGeometry,
    temperature_c: f64,
    current_a: f64,
) -> Result<TraceDcMetrics, TraceError> {
    if !trace.length_m.is_finite() || trace.length_m <= 0.0 {
        return Err(TraceError::InvalidLength);
    }
    let area_m2 = validate_cross_section_m2(trace.width_m, trace.thickness)?;
    let resistivity_ohm_m = copper_resistivity_ohm_m(temperature_c)?;
    if !current_a.is_finite() || current_a < 0.0 {
        return Err(TraceError::InvalidCurrent);
    }

    let resistance_ohm = resistivity_ohm_m * (trace.length_m / area_m2);
    if !resistance_ohm.is_finite() || resistance_ohm <= 0.0 {
        return Err(TraceError::OutOfRange);
    }
    let voltage_drop_v = current_a * resistance_ohm;
    let power_w = current_a * voltage_drop_v;
    if !voltage_drop_v.is_finite() || !power_w.is_finite() {
        return Err(TraceError::OutOfRange);
    }

    Ok(TraceDcMetrics {
        area_m2,
        resistivity_ohm_m,
        resistance_ohm,
        voltage_drop_v,
        power_w,
    })
}

/// Estimates the current in amperes ($A$) for a given temperature rise `temp_rise_c` ($\Delta T$ in
/// $^\circ\text{C}$) using the legacy IPC-2221 / IPC-D-275 empirical chart fit:
///
/// $$I = k \cdot (\Delta T)^{0.44} \cdot A_{\text{mil}^2}^{0.725}$$
///
/// where $k = 0.048$ for [`TraceLayer::External`] and $k = 0.024$ for [`TraceLayer::Internal`],
/// and $A_{\text{mil}^2}$ is the cross-sectional area in square mils
/// (IPC-2221 Section 6.2 Fig. 6-4: <https://standardclarity.com/standards/ipc-2221/>,
/// <https://www.protoexpress.com/blog/ipc-2221-circuit-board-design/>; chart reproduction in
/// Brooks & Adam 2015 Appendix 2 pp. 38–39,
/// <https://www.mathscinotes.com/wp-content/uploads/2016/06/pcbtempr.pdf>).
///
/// **Note:** This is the conservative empirical chart fit to the older IPC-2221 curves, not the
/// newer IPC-2152 standard's method.
///
/// # Errors
///
/// Returns a [`TraceError`] if `width_m`, `thickness`, or `temp_rise_c` is non-finite or not
/// positive, or if the result overflows or underflows to zero.
pub fn trace_current_for_temp_rise_a(
    width_m: f64,
    thickness: CopperThickness,
    layer: TraceLayer,
    temp_rise_c: f64,
) -> Result<f64, TraceError> {
    let area_m2 = validate_cross_section_m2(width_m, thickness)?;
    if !temp_rise_c.is_finite() || temp_rise_c <= 0.0 {
        return Err(TraceError::InvalidTemperatureRise);
    }

    let area_mil2 = area_m2 / (METRES_PER_MIL * METRES_PER_MIL);
    if !area_mil2.is_finite() || area_mil2 <= 0.0 {
        return Err(TraceError::OutOfRange);
    }

    let current_a = layer.ipc2221_k()
        * temp_rise_c.powf(IPC2221_TEMP_RISE_EXPONENT)
        * area_mil2.powf(IPC2221_AREA_EXPONENT);
    if !current_a.is_finite() || current_a <= 0.0 {
        return Err(TraceError::OutOfRange);
    }
    Ok(current_a)
}

/// Estimates the temperature rise $\Delta T$ in $^\circ\text{C}$ for a given positive current
/// `current_a` ($A$) by inverting the legacy IPC-2221 / IPC-D-275 empirical chart fit
/// ([`trace_current_for_temp_rise_a`]):
///
/// $$\Delta T = \left(\frac{I}{k \cdot A_{\text{mil}^2}^{0.725}}\right)^{1 / 0.44}$$
///
/// (IPC-2221 Section 6.2 Fig. 6-4: <https://standardclarity.com/standards/ipc-2221/>,
/// <https://www.protoexpress.com/blog/ipc-2221-circuit-board-design/>; chart reproduction in
/// Brooks & Adam 2015 Appendix 2 pp. 38–39,
/// <https://www.mathscinotes.com/wp-content/uploads/2016/06/pcbtempr.pdf>).
///
/// **Note:** This is the inverse of the conservative empirical chart fit to the older IPC-2221
/// curves, not the newer IPC-2152 standard's method.
///
/// # Errors
///
/// Returns a [`TraceError`] if `width_m`, `thickness`, or `current_a` is non-finite or not
/// positive, or if the result overflows or underflows to zero.
pub fn trace_temp_rise_for_current_c(
    width_m: f64,
    thickness: CopperThickness,
    layer: TraceLayer,
    current_a: f64,
) -> Result<f64, TraceError> {
    let area_m2 = validate_cross_section_m2(width_m, thickness)?;
    if !current_a.is_finite() || current_a <= 0.0 {
        return Err(TraceError::InvalidCurrent);
    }

    let area_mil2 = area_m2 / (METRES_PER_MIL * METRES_PER_MIL);
    if !area_mil2.is_finite() || area_mil2 <= 0.0 {
        return Err(TraceError::OutOfRange);
    }

    let denominator = layer.ipc2221_k() * area_mil2.powf(IPC2221_AREA_EXPONENT);
    if !denominator.is_finite() || denominator <= 0.0 {
        return Err(TraceError::OutOfRange);
    }

    let temp_rise_c = (current_a / denominator).powf(1.0 / IPC2221_TEMP_RISE_EXPONENT);
    if !temp_rise_c.is_finite() || temp_rise_c <= 0.0 {
        return Err(TraceError::OutOfRange);
    }
    Ok(temp_rise_c)
}
