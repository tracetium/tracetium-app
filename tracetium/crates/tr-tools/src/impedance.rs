//! Quasi-static characteristic impedance of PCB transmission lines: microstrip, centred stripline, coplanar
//! waveguide, and edge-coupled differential pairs in microstrip and stripline.
//!
//! All lines are lossless with a homogeneous dielectric and perfectly rectangular conductors. Dispersion, solder
//! mask, etch taper, copper roughness and off-centre striplines are not modelled.
//!
//! | Structure | Model | Range behind `in_range` |
//! |---|---|---|
//! | [`microstrip`] | Hammerstad and Jensen 1980 | `0.01 <= w/h <= 100`, `er <= 128` |
//! | [`stripline`] | Wheeler 1978 | `0.05 <= w/b`, `w'/(b - t) < 10`, `t/b <= 0.25` |
//! | [`coplanar_waveguide`] | conformal mapping, zero thickness | `0.1 <= w/h <= 4`, `s <= h` |
//! | [`microstrip_pair`] | Kirschning and Jansen 1984 | `0.1 <= w/h, s/h <= 10`, `er <= 18`; stricter with thickness |
//! | [`stripline_pair`] | Cohn 1955 | any for `t = 0`; else `w/b >= 0.35`, `t/b <= 0.1` |
//!
//! Outside its range a function still returns the value of the formula, with `in_range` set to `false`.
//!
//! # Sources
//!
//! - E. Hammerstad, O. Jensen, "Accurate Models for Microstrip Computer-Aided Design", IEEE MTT-S 1980, pp. 407-409;
//!   equations, thickness correction and accuracy as reproduced in <https://qucs.sourceforge.net/tech/node75.html>.
//! - M. Kirschning, R. H. Jansen, "Accurate Wide-Range Design Equations for the Frequency-Dependent Characteristic of
//!   Parallel Coupled Microstrip Lines", IEEE Trans. MTT-32, 1984, pp. 83-90 (static part), with the strip thickness
//!   correction of R. H. Jansen, both as reproduced in <https://qucs.sourceforge.net/tech/node77.html>.
//! - H. A. Wheeler, "Transmission-Line Properties of a Strip Line Between Parallel Planes", IEEE Trans. MTT-26, 1978,
//!   pp. 866-876; summarised in <https://en.wikipedia.org/wiki/Stripline>.
//! - S. B. Cohn, "Shielded Coupled-Strip Transmission Line", IRE Trans. MTT-3, October 1955, pp. 29-38.
//! - Coplanar waveguide: K. C. Gupta et al., "Microstrip Lines and Slotlines", as reproduced in
//!   <https://qucs.sourceforge.net/tech/node86.html>.

use std::{
    error::Error,
    f64::consts::{E, LN_2, PI},
    fmt,
};

/// Wave impedance of free space, in ohms (CODATA 2018).
pub const FREE_SPACE_IMPEDANCE_OHM: f64 = 376.730_313_668;

/// A trace on the surface of a dielectric over one reference plane.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Microstrip {
    /// Trace width in metres.
    pub width_m: f64,
    /// Dielectric height between the trace and the plane, in metres.
    pub height_m: f64,
    /// Copper thickness in metres; zero is allowed.
    pub thickness_m: f64,
    /// Relative permittivity of the dielectric, at least 1.
    pub relative_permittivity: f64,
}

/// A trace centred between two reference planes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Stripline {
    /// Trace width in metres.
    pub width_m: f64,
    /// Distance between the facing surfaces of the two planes, in metres (includes the trace thickness).
    pub plane_spacing_m: f64,
    /// Copper thickness in metres; zero is allowed.
    pub thickness_m: f64,
    /// Relative permittivity of the dielectric, at least 1.
    pub relative_permittivity: f64,
}

/// What lies on the far side of the dielectric of a coplanar waveguide.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CoplanarBacking {
    /// Air; the only ground is the coplanar copper.
    Air,
    /// A ground plane connected to the coplanar ground.
    GroundPlane,
}

/// A surface trace between two wide coplanar ground areas. Copper thickness is not modelled.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CoplanarWaveguide {
    /// Trace width in metres.
    pub width_m: f64,
    /// Gap between the trace and the coplanar ground on each side, in metres.
    pub gap_m: f64,
    /// Dielectric height in metres.
    pub height_m: f64,
    /// Relative permittivity of the dielectric, at least 1.
    pub relative_permittivity: f64,
    /// Ground plane or air below the dielectric.
    pub backing: CoplanarBacking,
}

/// Two equal microstrip traces side by side.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MicrostripPair {
    /// Geometry of each trace.
    pub line: Microstrip,
    /// Edge-to-edge spacing in metres.
    pub spacing_m: f64,
}

/// Two equal centred stripline traces side by side.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StriplinePair {
    /// Geometry of each trace.
    pub line: Stripline,
    /// Edge-to-edge spacing in metres.
    pub spacing_m: f64,
}

/// Result for a single line, or for one mode of a pair.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LineImpedance {
    /// Characteristic impedance in ohms.
    pub impedance_ohm: f64,
    /// Effective relative permittivity; the propagation delay is its square root over the speed of light.
    pub effective_permittivity: f64,
    /// Whether the geometry lies in the range documented on the function that produced the result.
    pub in_range: bool,
}

/// Result for an edge-coupled pair.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PairImpedance {
    /// Each trace to ground with both traces driven alike.
    pub even: LineImpedance,
    /// Each trace to ground with the traces driven in opposition.
    pub odd: LineImpedance,
}

impl PairImpedance {
    /// Differential impedance in ohms: twice the odd-mode impedance.
    pub fn differential_ohm(self) -> f64 {
        2.0 * self.odd.impedance_ohm
    }

    /// Common-mode impedance in ohms: half the even-mode impedance.
    pub fn common_ohm(self) -> f64 {
        self.even.impedance_ohm / 2.0
    }
}

/// An invalid dimension or a result outside the representable range.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ImpedanceError {
    /// The trace width is not finite and positive.
    InvalidWidth,
    /// The dielectric height or plane spacing is not finite and positive.
    InvalidHeight,
    /// The copper thickness is negative, not finite, or fills the plane spacing.
    InvalidThickness,
    /// The spacing or gap is not finite and positive.
    InvalidSpacing,
    /// The relative permittivity is not finite or is below one.
    InvalidPermittivity,
    /// The result cannot be represented.
    OutOfRange,
}

impl fmt::Display for ImpedanceError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::InvalidWidth => "trace width must be finite and positive",
            Self::InvalidHeight => "dielectric height or plane spacing must be finite and positive",
            Self::InvalidThickness => {
                "copper thickness must be finite, non-negative, and smaller than the plane spacing"
            }
            Self::InvalidSpacing => "spacing or gap must be finite and positive",
            Self::InvalidPermittivity => "relative permittivity must be finite and at least one",
            Self::OutOfRange => "line dimensions or impedance are outside the numerical range",
        })
    }
}

impl Error for ImpedanceError {}

/// Impedance of a microstrip by the equations of Hammerstad and Jensen, including their thickness correction.
///
/// Stated accuracy for zero thickness: impedance in air 0.01% for `w/h <= 1` and 0.03% for `w/h <= 1000`, effective
/// permittivity 0.2% for `er < 128` and `0.01 <= w/h <= 100`; that range sets `in_range`. The source gives no limit
/// for the thickness.
///
/// With thickness, compared with our own field calculation (`tests/it/microstrip_field.rs`) for `0.1 <= w/h <= 10`,
/// `0.01 <= t/h <= 0.5` and `er` from 1 to 10: the impedance differs by at most 0.6% and the effective permittivity by
/// 1.6% while the trace is at least as wide as thick; for a trace thicker than wide by up to 5.2% and 9.4%.
///
/// # Errors
///
/// Returns an [`ImpedanceError`] for invalid dimensions or a non-representable result.
pub fn microstrip(line: Microstrip) -> Result<LineImpedance, ImpedanceError> {
    check_microstrip(line)?;
    let er = line.relative_permittivity;
    let u = line.width_m / line.height_m;
    let (widening_air, widening) = microstrip_widening(u, line.thickness_m / line.height_m, er);
    let permittivity = microstrip_permittivity(u + widening, er);
    let air = microstrip_air_impedance(u + widening);
    result(
        air / permittivity.sqrt(),
        permittivity * thickness_factor(u, widening_air, widening),
        (0.01..=100.0).contains(&u) && er <= 128.0,
    )
}

/// Impedance of a centred stripline by Wheeler's equation, including copper thickness.
///
/// Stated accuracy is 0.5% for an effective width below ten times `b - t`. `in_range` also requires `w/b >= 0.05`
/// and `t/b <= 0.25`, our own limits: a separate field calculation agreed within about 1.2% there.
///
/// # Errors
///
/// Returns an [`ImpedanceError`] for invalid dimensions or a non-representable result.
pub fn stripline(line: Stripline) -> Result<LineImpedance, ImpedanceError> {
    check_stripline(line)?;
    let (width, thickness) = normalized(line);
    let effective = stripline_effective_width(width, thickness);
    result(
        stripline_air_impedance(width, thickness) / line.relative_permittivity.sqrt(),
        line.relative_permittivity,
        width >= 0.05 && thickness <= 0.25 && effective < 10.0 * (1.0 - thickness),
    )
}

/// Impedance of a coplanar waveguide with wide coplanar grounds, by conformal mapping for zero copper thickness.
///
/// The source states no geometric limits. `in_range` is our own limit, `0.1 <= w/h <= 4` and `gap <= h`: a separate
/// field calculation of the zero-thickness line agreed within about 2% there. Wider gaps over a ground plane read
/// high.
///
/// Real copper lowers the impedance: in the same calculation, for a gap of half the height, this function read 4% to
/// 7% high for a thickness of a tenth of the gap and 11% to 20% high for a third of the gap.
///
/// # Errors
///
/// Returns an [`ImpedanceError`] for invalid dimensions or a non-representable result.
pub fn coplanar_waveguide(line: CoplanarWaveguide) -> Result<LineImpedance, ImpedanceError> {
    positive(line.width_m, ImpedanceError::InvalidWidth)?;
    positive(line.gap_m, ImpedanceError::InvalidSpacing)?;
    positive(line.height_m, ImpedanceError::InvalidHeight)?;
    check_permittivity(line.relative_permittivity)?;

    let outer = line.width_m + 2.0 * line.gap_m;
    let inner_angle = PI * line.width_m / (4.0 * line.height_m);
    let outer_angle = PI * outer / (4.0 * line.height_m);
    let air = elliptic_ratio(line.width_m / outer, complement(line.width_m / outer));
    let excess = line.relative_permittivity - 1.0;
    let (capacitance, permittivity) = match line.backing {
        CoplanarBacking::Air => {
            // sinh(a) / sinh(b), written so that thin boards do not overflow.
            let modulus = (inner_angle - outer_angle).exp() * (-2.0 * inner_angle).exp_m1()
                / (-2.0 * outer_angle).exp_m1();
            let substrate = elliptic_ratio(modulus, complement(modulus));
            (2.0 * air, 1.0 + excess * substrate / (2.0 * air))
        }
        CoplanarBacking::GroundPlane => {
            let substrate = tanh_quotient_ratio(inner_angle, outer_angle);
            let sum = air + substrate;
            (sum, 1.0 + excess * substrate / sum)
        }
    };
    let relative_width = line.width_m / line.height_m;
    result(
        FREE_SPACE_IMPEDANCE_OHM / (2.0 * capacitance * permittivity.sqrt()),
        permittivity,
        (0.1..=4.0).contains(&relative_width) && line.gap_m <= line.height_m,
    )
}

/// Even- and odd-mode impedance of an edge-coupled microstrip pair by the static equations of Kirschning and Jansen.
///
/// Stated accuracy for zero thickness is 0.6% for `0.1 <= w/h <= 10`, `0.1 <= s/h <= 10` and `er <= 18`. Thickness is
/// covered by Jansen's correction, applied to the single-line widening of Hammerstad and Jensen. It is stated for
/// `s` much larger than `2 t`; `in_range` takes that as `s >= 5 t`. A separate field calculation for `t/h` up to 0.25
/// agreed within about 3% in most of that range; the worst point, `w = 0.2 h` with `s = 0.1 h`, read 8% low.
/// With thickness `in_range` also requires `er >= 2` and `w/h >= 0.2`, our own limits: at that point the odd mode reads
/// 16% low in air, and also 16% low for `er = 2` with `w = 0.1 h`.
///
/// The pair equations have no thickness correction for the effective permittivity, so we apply the single-line factor
/// of Hammerstad and Jensen to both modes. Against the same calculation the even mode then reads up to 3.5% low and
/// the odd mode high: up to 5% on ordinary boards, up to 9% for narrow traces on `er = 10`. The error of the delay is
/// half of that.
///
/// # Errors
///
/// Returns an [`ImpedanceError`] for invalid dimensions or a non-representable result.
pub fn microstrip_pair(pair: MicrostripPair) -> Result<PairImpedance, ImpedanceError> {
    let line = pair.line;
    check_microstrip(line)?;
    positive(pair.spacing_m, ImpedanceError::InvalidSpacing)?;
    let er = line.relative_permittivity;
    let u = line.width_m / line.height_m;
    let g = pair.spacing_m / line.height_m;
    let thickness = line.thickness_m / line.height_m;

    let (even_width, odd_width, factor) = if thickness > 0.0 {
        let (widening_air, widening) = microstrip_widening(u, thickness, er);
        let gap_widening = 2.0 * thickness / (g * er);
        let even = u + widening * (1.0 - 0.5 * (-0.69 * widening / gap_widening).exp());
        let factor = thickness_factor(u, widening_air, widening);
        (even, even + gap_widening, factor)
    } else {
        (u, u, 1.0)
    };
    let in_range = (0.1..=10.0).contains(&u)
        && (0.1..=10.0).contains(&g)
        && er <= 18.0
        && (thickness == 0.0
            || (u >= 0.2 && er >= 2.0 && pair.spacing_m >= 5.0 * line.thickness_m));
    let mode = |width: f64, permittivity: f64, coupling: f64| {
        let air = microstrip_air_impedance(width);
        let coupled = air / (1.0 - air / FREE_SPACE_IMPEDANCE_OHM * coupling);
        result(
            coupled / permittivity.sqrt(),
            permittivity * factor,
            in_range,
        )
    };
    Ok(PairImpedance {
        even: mode(
            even_width,
            even_mode_permittivity(even_width, g, er),
            even_mode_coupling(even_width, g),
        )?,
        odd: mode(
            odd_width,
            odd_mode_permittivity(odd_width, g, er),
            odd_mode_coupling(odd_width, g),
        )?,
    })
}

/// Even- and odd-mode impedance of an edge-coupled, centred stripline pair by Cohn's equations.
///
/// Exact for zero thickness. With thickness, the fringing-capacitance correction is stated for `w/b >= 0.35` and
/// `t/b <= 0.1`, which sets `in_range`. Of Cohn's two odd-mode expressions we use the one for close spacing
/// everywhere, capped at the isolated line: the other one, meant for `s >= 5 t`, reads up to 5% high near that limit.
/// A separate field calculation agreed within 2.5% in the odd mode for `w/b >= 0.1`, and in the even mode within 2%
/// in range, but only 9% for `w/b = 0.1` with `t/b = 0.1`.
///
/// # Errors
///
/// Returns an [`ImpedanceError`] for invalid dimensions or a non-representable result.
pub fn stripline_pair(pair: StriplinePair) -> Result<PairImpedance, ImpedanceError> {
    let line = pair.line;
    check_stripline(line)?;
    positive(pair.spacing_m, ImpedanceError::InvalidSpacing)?;
    let (width, thickness) = normalized(line);
    let spacing = pair.spacing_m / line.plane_spacing_m;

    // Admittances of the zero-thickness lines in air, times the wave impedance of free space.
    let trace = PI * width / 2.0;
    let pitch = PI * (width + spacing) / 2.0;
    let thin_even = 4.0 * tanh_product_ratio(trace, pitch);
    let thin_odd = 4.0 * tanh_quotient_ratio(trace, pitch);

    let (even, odd) = if thickness > 0.0 {
        let thin_single = 4.0 * tanh_ratio(trace);
        // Wheeler supplies only the relative effect of thickness, so the limit t = 0 stays exact.
        let single = thin_single * stripline_air_impedance(width, 0.0)
            / stripline_air_impedance(width, thickness);
        let fringe = stripline_fringing(thickness);
        let thin_fringe = stripline_fringing(0.0);
        let scale = fringe / thin_fringe;
        let even = single - scale * (thin_single - thin_even);
        let odd = thin_odd + (single - thin_single) - 2.0 * (fringe - thin_fringe)
            + 2.0 * thickness / spacing;
        // Coupling only adds capacitance in the odd mode.
        (even, odd.max(single))
    } else {
        (thin_even, thin_odd)
    };

    let er = line.relative_permittivity;
    let in_range = thickness == 0.0 || (width >= 0.35 && thickness <= 0.1);
    let mode = |admittance: f64| {
        result(
            FREE_SPACE_IMPEDANCE_OHM / (admittance * er.sqrt()),
            er,
            in_range,
        )
    };
    Ok(PairImpedance {
        even: mode(even)?,
        odd: mode(odd)?,
    })
}

fn positive(value: f64, error: ImpedanceError) -> Result<(), ImpedanceError> {
    if value.is_finite() && value > 0.0 {
        Ok(())
    } else {
        Err(error)
    }
}

fn check_permittivity(value: f64) -> Result<(), ImpedanceError> {
    if value.is_finite() && value >= 1.0 {
        Ok(())
    } else {
        Err(ImpedanceError::InvalidPermittivity)
    }
}

fn check_microstrip(line: Microstrip) -> Result<(), ImpedanceError> {
    positive(line.width_m, ImpedanceError::InvalidWidth)?;
    positive(line.height_m, ImpedanceError::InvalidHeight)?;
    if !line.thickness_m.is_finite() || line.thickness_m < 0.0 {
        return Err(ImpedanceError::InvalidThickness);
    }
    check_permittivity(line.relative_permittivity)
}

fn check_stripline(line: Stripline) -> Result<(), ImpedanceError> {
    positive(line.width_m, ImpedanceError::InvalidWidth)?;
    positive(line.plane_spacing_m, ImpedanceError::InvalidHeight)?;
    if !line.thickness_m.is_finite()
        || line.thickness_m < 0.0
        || line.thickness_m >= line.plane_spacing_m
    {
        return Err(ImpedanceError::InvalidThickness);
    }
    check_permittivity(line.relative_permittivity)
}

fn result(
    impedance_ohm: f64,
    effective_permittivity: f64,
    in_range: bool,
) -> Result<LineImpedance, ImpedanceError> {
    let representable = |value: f64| value.is_finite() && value > 0.0;
    if !representable(impedance_ohm) || !representable(effective_permittivity) {
        return Err(ImpedanceError::OutOfRange);
    }
    Ok(LineImpedance {
        impedance_ohm,
        effective_permittivity,
        in_range,
    })
}

/// `K(k) / K(k')` of the complete elliptic integral of the first kind, by the arithmetic-geometric mean. The
/// complementary modulus `k'` is an argument because `sqrt(1 - k^2)` loses all its digits when `k` is close to one.
fn elliptic_ratio(modulus: f64, complement: f64) -> f64 {
    let mean = |mut a: f64, mut b: f64| {
        if b == 0.0 {
            return 0.0;
        }
        // Convergence is quadratic; the count covers every positive double.
        for _ in 0..40 {
            (a, b) = ((a + b) / 2.0, (a * b).sqrt());
        }
        a
    };
    mean(1.0, modulus) / mean(1.0, complement)
}

/// Complementary modulus for a modulus that is not close to one.
fn complement(modulus: f64) -> f64 {
    ((1.0 - modulus) * (1.0 + modulus)).sqrt()
}

/// Hyperbolic secant of a non-negative argument, without overflow.
fn sech(x: f64) -> f64 {
    2.0 * (-x).exp() / (1.0 + (-2.0 * x).exp())
}

/// [`elliptic_ratio`] for the modulus `tanh(a)`.
fn tanh_ratio(a: f64) -> f64 {
    elliptic_ratio(a.tanh(), sech(a))
}

/// [`elliptic_ratio`] for the modulus `tanh(a) tanh(b)`.
fn tanh_product_ratio(a: f64, b: f64) -> f64 {
    elliptic_ratio(a.tanh() * b.tanh(), sech(a).hypot(a.tanh() * sech(b)))
}

/// [`elliptic_ratio`] for the modulus `tanh(a) / tanh(b)`, `a < b`.
fn tanh_quotient_ratio(a: f64, b: f64) -> f64 {
    // sech(b) / sech(a), finite even where both vanish.
    let decay = (a - b).exp() * (1.0 + (-2.0 * a).exp()) / (1.0 + (-2.0 * b).exp());
    elliptic_ratio(a.tanh() / b.tanh(), sech(a) * complement(decay) / b.tanh())
}

/// Hammerstad and Jensen: impedance in air of a zero-thickness microstrip.
fn microstrip_air_impedance(u: f64) -> f64 {
    let f = 6.0 + (2.0 * PI - 6.0) * (-(30.666 / u).powf(0.7528)).exp();
    FREE_SPACE_IMPEDANCE_OHM / (2.0 * PI) * (f / u + (1.0 + 4.0 / (u * u)).sqrt()).ln()
}

/// Hammerstad and Jensen: effective permittivity of a zero-thickness microstrip.
fn microstrip_permittivity(u: f64, er: f64) -> f64 {
    let a = 1.0
        + ((u.powi(4) + (u / 52.0).powi(2)) / (u.powi(4) + 0.432)).ln() / 49.0
        + (1.0 + (u / 18.1).powi(3)).ln() / 18.7;
    let b = 0.564 * ((er - 0.9) / (er + 3.0)).powf(0.053);
    (er + 1.0) / 2.0 + (er - 1.0) / 2.0 * (1.0 + 10.0 / u).powf(-a * b)
}

/// Hammerstad and Jensen: added `w/h` due to thickness, in air and on the dielectric.
fn microstrip_widening(u: f64, thickness: f64, er: f64) -> (f64, f64) {
    if thickness == 0.0 {
        return (0.0, 0.0);
    }
    let tanh = (6.517 * u).sqrt().tanh();
    let air = thickness / PI * (1.0 + 4.0 * E * tanh * tanh / thickness).ln();
    (air, air / 2.0 * (1.0 + 1.0 / (er - 1.0).sqrt().cosh()))
}

/// Hammerstad and Jensen: factor on the effective permittivity due to thickness, for the widths of
/// [`microstrip_widening`].
fn thickness_factor(u: f64, widening_air: f64, widening: f64) -> f64 {
    (microstrip_air_impedance(u + widening_air) / microstrip_air_impedance(u + widening)).powi(2)
}

/// Kirschning and Jansen, static even-mode effective permittivity.
fn even_mode_permittivity(u: f64, g: f64, er: f64) -> f64 {
    let v = u * (20.0 + g * g) / (10.0 + g * g) + g * (-g).exp();
    microstrip_permittivity(v, er)
}

/// Kirschning and Jansen, static odd-mode effective permittivity.
fn odd_mode_permittivity(u: f64, g: f64, er: f64) -> f64 {
    let single = microstrip_permittivity(u, er);
    let mean = (er + 1.0) / 2.0;
    let a = 0.7287 * (single - mean) * (1.0 - (-0.179 * u).exp());
    let b = 0.747 * er / (0.15 + er);
    let c = b - (b - 0.207) * (-0.414 * u).exp();
    let d = 0.593 + 0.694 * (-0.562 * u).exp();
    (mean + a - single) * (-c * g.powf(d)).exp() + single
}

/// Kirschning and Jansen, `Q2`.
fn spacing_factor(g: f64) -> f64 {
    1.0 + 0.7519 * g + 0.189 * g.powf(2.31)
}

/// Kirschning and Jansen, `Q4`.
fn even_mode_coupling(u: f64, g: f64) -> f64 {
    let q1 = 0.8695 * u.powf(0.194);
    let q3 = 0.1975
        + (16.6 + (8.4 / g).powi(6)).powf(-0.387)
        + (g.powi(10) / (1.0 + (g / 3.4).powi(10))).ln() / 241.0;
    let decay = (-g).exp();
    q1 / spacing_factor(g) * 2.0 / (decay * u.powf(q3) + (2.0 - decay) * u.powf(-q3))
}

/// Kirschning and Jansen, `Q10`.
fn odd_mode_coupling(u: f64, g: f64) -> f64 {
    let q5 = 1.794 + 1.14 * (1.0 + 0.638 / (g + 0.517 * g.powf(2.43))).ln();
    let q6 = 0.2305
        + (g.powi(10) / (1.0 + (g / 5.8).powi(10))).ln() / 281.3
        + (1.0 + 0.598 * g.powf(1.154)).ln() / 5.1;
    let q7 = (10.0 + 190.0 * g * g) / (1.0 + 82.3 * g.powi(3));
    let q8 = (-6.5 - 0.95 * g.ln() - (g / 0.15).powi(5)).exp();
    let q9 = q7.ln() * (q8 + 1.0 / 16.5);
    even_mode_coupling(u, g) - q5 / spacing_factor(g) * u.powf(q6 * u.powf(-q9))
}

/// Width and thickness of a stripline relative to the plane spacing.
fn normalized(line: Stripline) -> (f64, f64) {
    (
        line.width_m / line.plane_spacing_m,
        line.thickness_m / line.plane_spacing_m,
    )
}

/// Wheeler: width of the equivalent thin strip, relative to the plane spacing.
fn stripline_effective_width(width: f64, thickness: f64) -> f64 {
    if thickness == 0.0 {
        return width;
    }
    let exponent = 6.0 * (1.0 - thickness) / (3.0 - thickness);
    let planes = (thickness / (2.0 - thickness)).powi(2);
    let edge = (0.0796 * thickness / (width + 1.1 * thickness)).powf(exponent);
    width + thickness / PI * (1.0 - 0.5 * (planes + edge).ln())
}

/// Wheeler: impedance in air of a centred stripline.
fn stripline_air_impedance(width: f64, thickness: f64) -> f64 {
    let x = 8.0 / PI * (1.0 - thickness) / stripline_effective_width(width, thickness);
    FREE_SPACE_IMPEDANCE_OHM / (4.0 * PI) * (1.0 + x / 2.0 * (x + (x * x + 6.27).sqrt())).ln()
}

/// Cohn: fringing capacitance of one strip corner to one plane, relative to the permittivity.
fn stripline_fringing(thickness: f64) -> f64 {
    if thickness == 0.0 {
        return 2.0 * LN_2 / PI;
    }
    let y = 1.0 / (1.0 - thickness);
    (2.0 * y * (y + 1.0).ln() - (y - 1.0) * (y * y - 1.0).ln()) / PI
}

#[cfg(test)]
mod tests {
    use super::*;

    const MIL: f64 = 2.54e-5;
    const UM: f64 = 1e-6;

    fn strip(width_m: f64, height_m: f64, thickness_m: f64, er: f64) -> Microstrip {
        Microstrip {
            width_m,
            height_m,
            thickness_m,
            relative_permittivity: er,
        }
    }

    fn buried(width_m: f64, plane_spacing_m: f64, thickness_m: f64, er: f64) -> Stripline {
        Stripline {
            width_m,
            plane_spacing_m,
            thickness_m,
            relative_permittivity: er,
        }
    }

    fn coplanar(width: f64, gap: f64, height: f64, backing: CoplanarBacking) -> CoplanarWaveguide {
        CoplanarWaveguide {
            width_m: width,
            gap_m: gap,
            height_m: height,
            relative_permittivity: 10.0,
            backing,
        }
    }

    #[track_caller]
    fn assert_close(actual: f64, expected: f64, relative: f64) {
        assert!(
            (actual / expected - 1.0).abs() <= relative,
            "{actual} differs from {expected} by more than {relative}"
        );
    }

    /// Table 1 of "Calculation of PCB Track Impedance", <https://www.polarinstruments.com/support/cits/IPC1999.pdf>:
    /// field calculation for t = 35 um, h = 794 um, er = 4.2.
    #[test]
    fn microstrip_agrees_with_published_field_calculation() {
        for (width_um, expected) in [(3300.0, 30.09), (1500.0, 50.63), (450.0, 89.63)] {
            let line = microstrip(strip(width_um * UM, 794.0 * UM, 35.0 * UM, 4.2)).unwrap();
            assert_close(line.impedance_ohm, expected, 0.002);
            assert!(line.in_range);
        }
    }

    /// Worked example 2 of M. Steer, "Fundamentals of Microwave and RF Design", section 4.4 (LibreTexts):
    /// w = 600 um, h = 635 um, er = 4.1.
    #[test]
    fn microstrip_agrees_with_textbook_example() {
        let line = microstrip(strip(600.0 * UM, 635.0 * UM, 0.0, 4.1)).unwrap();
        assert_close(line.impedance_ohm, 75.4, 0.003);
        assert_close(line.effective_permittivity, 2.967, 0.001);
    }

    /// Exact zero-thickness solution of Cohn: `Z0 sqrt(er) = 30 pi K(k') / K(k)`, `k = tanh(pi w / 2 b)`.
    /// At `k = 1 / sqrt(2)` both integrals are equal, which needs no elliptic integral at all.
    #[test]
    fn thin_stripline_agrees_with_exact_solution() {
        let balanced = 2.0 / PI * 0.5_f64.sqrt().atanh();
        let line = stripline(buried(balanced, 1.0, 0.0, 1.0)).unwrap();
        assert_close(line.impedance_ohm, FREE_SPACE_IMPEDANCE_OHM / 4.0, 0.0055);
        for width in [0.05, 0.2, 0.5, 1.0, 3.0, 9.0] {
            let line = stripline(buried(width, 1.0, 0.0, 1.0)).unwrap();
            let exact = FREE_SPACE_IMPEDANCE_OHM / (4.0 * tanh_ratio(PI * width / 2.0));
            assert_close(line.impedance_ohm, exact, 0.0055);
        }
    }

    /// Table 1, first row, of the asymmetric coplanar waveguide paper in JATIT vol. 99 no. 9 (2021),
    /// <http://www.jatit.org/volumes/Vol99No9/16Vol99No9.pdf>: trace 2 mm, gaps 1 mm, h = 2 mm, er = 10. The paper
    /// lists 42.9 ohm and 6.08 from its own mapping, 45.3 ohm and 5.98 from a full-wave solver.
    #[test]
    fn grounded_coplanar_waveguide_agrees_with_published_values() {
        let line =
            coplanar_waveguide(coplanar(2e-3, 1e-3, 2e-3, CoplanarBacking::GroundPlane)).unwrap();
        assert_close(line.impedance_ohm, 42.9, 0.01);
        assert_close(line.effective_permittivity, 6.08, 0.002);
        assert_close(line.impedance_ohm, 45.3, 0.06);
        assert_close(line.effective_permittivity, 5.98, 0.02);
    }

    /// On a very thick board both variants become a waveguide on a dielectric half-space, whose impedance is
    /// `eta / (4 sqrt((er + 1) / 2))` when `w / (w + 2 s) = 1 / sqrt(2)`.
    #[test]
    fn coplanar_waveguide_on_thick_board_reaches_half_space_limit() {
        let gap = (2.0_f64.sqrt() - 1.0) / 2.0;
        for backing in [CoplanarBacking::Air, CoplanarBacking::GroundPlane] {
            let line = coplanar_waveguide(coplanar(1.0, gap, 1e4, backing)).unwrap();
            assert_close(line.effective_permittivity, 5.5, 1e-6);
            assert_close(
                line.impedance_ohm,
                FREE_SPACE_IMPEDANCE_OHM / (4.0 * 5.5_f64.sqrt()),
                1e-6,
            );
        }
    }

    /// Example 5.6.1 of M. Steer, "Microwave and RF Design II", section 5.6 (LibreTexts): er = 10, w = h = 500 um,
    /// s = 250 um. The book reads the values from plots, hence the tolerance.
    #[test]
    fn microstrip_pair_agrees_with_textbook_example() {
        let pair = microstrip_pair(MicrostripPair {
            line: strip(500.0 * UM, 500.0 * UM, 0.0, 10.0),
            spacing_m: 250.0 * UM,
        })
        .unwrap();
        assert_close(pair.even.impedance_ohm, 59.0, 0.005);
        assert_close(pair.odd.impedance_ohm, 37.0, 0.005);
        assert_close(pair.even.effective_permittivity, 7.28, 0.005);
        assert_close(pair.odd.effective_permittivity, 5.82, 0.005);
        assert!(pair.even.in_range && pair.odd.in_range);
    }

    /// Edge-coupled table of the Rogers note "Design Equations for Broadside and Edgewise Coupled Stripline":
    /// board thickness, width (inch), coupling (dB) and `sqrt(Ze Zo)` for s = 0.005 inch. The planes are two boards
    /// apart. The note lists material names; the permittivities are the makers' nominal values.
    #[test]
    fn thin_stripline_pair_agrees_with_published_coupler_table() {
        for (er, board, width, coupling_db, impedance) in [
            (2.20, 0.031, 0.025, 9.74, 68.53),
            (2.33, 0.031, 0.025, 9.74, 66.59),
            (2.94, 0.030, 0.020, 9.30, 64.96),
            (6.15, 0.025, 0.015, 9.65, 47.77),
            (10.2, 0.025, 0.010, 8.89, 43.78),
            (3.27, 0.030, 0.025, 9.95, 55.47),
        ] {
            let pair = stripline_pair(StriplinePair {
                line: buried(width, 2.0 * board, 0.0, er),
                spacing_m: 0.005,
            })
            .unwrap();
            let (even, odd) = (pair.even.impedance_ohm, pair.odd.impedance_ohm);
            assert_close((even * odd).sqrt(), impedance, 0.002);
            let coupling = -20.0 * ((even - odd) / (even + odd)).log10();
            assert!((coupling - coupling_db).abs() < 0.01, "{coupling}");
        }
    }

    /// Table 6.2 of H. Johnson, M. Graham, "High-Speed Signal Propagation", chapter 6: field-solver differential
    /// impedance for er = 4.3 and half-ounce copper (t = 0.68 mil). Rows with h = b / 2: b, w, s in mil, ohms.
    #[test]
    fn stripline_pair_agrees_with_published_field_calculation() {
        for (planes, width, spacing, expected) in [
            (10.0, 3.0, 7.0, 101.2),
            (10.0, 4.0, 40.0, 94.6),
            (14.0, 3.0, 4.5, 101.8),
            (14.0, 4.0, 6.5, 100.6),
            (14.0, 5.0, 13.0, 100.9),
            (14.0, 6.0, 40.0, 95.0),
            (20.0, 3.0, 3.7, 100.6),
            (20.0, 4.0, 5.0, 101.6),
            (20.0, 5.0, 6.5, 101.4),
            (20.0, 6.0, 8.5, 100.7),
            (20.0, 7.0, 12.0, 100.5),
            (20.0, 8.0, 25.0, 100.3),
            (30.0, 3.0, 3.5, 101.0),
            (30.0, 4.0, 4.3, 100.7),
            (30.0, 5.0, 5.3, 101.2),
            (30.0, 6.0, 6.3, 100.9),
            (30.0, 7.0, 7.5, 101.0),
            (30.0, 8.0, 9.0, 100.9),
            (30.0, 9.0, 11.0, 101.0),
            (30.0, 10.0, 13.0, 100.0),
            (30.0, 11.0, 17.0, 100.3),
            (30.0, 12.0, 25.0, 100.5),
        ] {
            let pair = stripline_pair(StriplinePair {
                line: buried(width * MIL, planes * MIL, 0.68 * MIL, 4.3),
                spacing_m: spacing * MIL,
            })
            .unwrap();
            assert_close(pair.differential_ohm(), expected, 0.015);
            assert_eq!(pair.odd.in_range, width / planes >= 0.35);
        }
    }

    /// Above `w/b` = 12 the modulus `tanh(pi w / 2 b)` rounds to one.
    #[test]
    fn wide_stripline_pairs_stay_close_to_the_single_line() {
        for width in [13.0, 20.0] {
            for thickness in [0.0, 0.05] {
                let line = buried(width, 1.0, thickness, 1.0);
                let single = stripline(line).unwrap().impedance_ohm;
                let pair = stripline_pair(StriplinePair {
                    line,
                    spacing_m: 1.0,
                })
                .unwrap();
                assert_close(pair.even.impedance_ohm, single, 0.01);
                assert_close(pair.odd.impedance_ohm, single, 0.01);
                assert!(pair.even.impedance_ohm > pair.odd.impedance_ohm);
            }
        }
        // Plate capacitance plus the exact fringing constant of a wide strip.
        let plates = FREE_SPACE_IMPEDANCE_OHM / (4.0 * (100.0 + 2.0 * LN_2 / PI));
        let pair = stripline_pair(StriplinePair {
            line: buried(100.0, 1.0, 0.0, 1.0),
            spacing_m: 1.0,
        })
        .unwrap();
        assert_close(pair.even.impedance_ohm, plates, 1e-3);
        assert_close(pair.odd.impedance_ohm, plates, 1e-3);
    }

    /// A very wide grounded coplanar trace is a parallel-plate line with fringing, as a microstrip is.
    #[test]
    fn wide_grounded_coplanar_waveguide_approaches_a_microstrip() {
        for width in [20.0, 30.0, 100.0] {
            let line = coplanar_waveguide(coplanar(width, 1.0, 1.0, CoplanarBacking::GroundPlane))
                .unwrap();
            let open = microstrip(strip(width, 1.0, 0.0, 10.0)).unwrap();
            assert_close(line.impedance_ohm, open.impedance_ohm, 0.03);
        }
    }

    /// Not a published value: two separate field calculations (boundary elements and finite elements) for
    /// w = 0.3 mm, s = h = 0.2 mm, t = 35 um, er = 4.3 gave the same odd-mode permittivity within 0.1%.
    #[test]
    fn close_microstrip_pair_with_thick_copper_agrees_with_field_calculation() {
        let pair = microstrip_pair(MicrostripPair {
            line: strip(300.0 * UM, 200.0 * UM, 35.0 * UM, 4.3),
            spacing_m: 200.0 * UM,
        })
        .unwrap();
        assert_close(pair.even.impedance_ohm, 62.93, 0.02);
        assert_close(pair.odd.impedance_ohm, 46.03, 0.02);
        assert_close(pair.even.effective_permittivity, 3.335, 0.02);
        assert_close(pair.odd.effective_permittivity, 2.697, 0.04);
    }

    #[test]
    fn distant_pairs_behave_as_two_isolated_lines() {
        let line = strip(0.3e-3, 0.2e-3, 35.0 * UM, 4.3);
        let isolated = microstrip(line).unwrap();
        let single = isolated.impedance_ohm;
        let pair = microstrip_pair(MicrostripPair {
            line,
            spacing_m: 2e-3,
        })
        .unwrap();
        assert_close(pair.differential_ohm(), 2.0 * single, 0.02);
        assert_close(pair.common_ohm(), single / 2.0, 0.02);
        for mode in [pair.even, pair.odd] {
            assert_close(
                mode.effective_permittivity,
                isolated.effective_permittivity,
                0.02,
            );
        }

        for width in [0.1e-3, 0.3e-3] {
            let line = buried(width, 0.5e-3, 17.0 * UM, 4.3);
            let single = stripline(line).unwrap().impedance_ohm;
            let pair = stripline_pair(StriplinePair {
                line,
                spacing_m: 5e-3,
            })
            .unwrap();
            assert_close(pair.differential_ohm(), 2.0 * single, 0.006);
            assert_close(pair.common_ohm(), single / 2.0, 0.006);
        }
    }

    #[test]
    fn geometry_outside_the_documented_range_is_flagged() {
        assert!(!microstrip(strip(200.0, 1.0, 0.0, 4.3)).unwrap().in_range);
        assert!(!stripline(buried(0.01, 1.0, 0.0, 4.3)).unwrap().in_range);
        let wide_gap = coplanar(1.0, 2.0, 1.0, CoplanarBacking::GroundPlane);
        assert!(!coplanar_waveguide(wide_gap).unwrap().in_range);
        let pair = |spacing_m| {
            microstrip_pair(MicrostripPair {
                line: strip(1.0, 1.0, 0.1, 4.3),
                spacing_m,
            })
            .unwrap()
        };
        assert!(pair(0.6).odd.in_range);
        assert!(!pair(0.4).odd.in_range);
        for (width, thickness, er, expected) in [
            (1.0, 0.1, 2.0, true),
            (1.0, 0.1, 1.9, false),
            (1.0, 0.0, 1.0, true),
            (0.2, 0.02, 4.3, true),
            (0.19, 0.02, 4.3, false),
            (0.1, 0.0, 4.3, true),
        ] {
            let pair = microstrip_pair(MicrostripPair {
                line: strip(width, 1.0, thickness, er),
                spacing_m: 1.0,
            })
            .unwrap();
            assert_eq!(pair.even.in_range, expected);
            assert_eq!(pair.odd.in_range, expected);
        }
    }

    #[test]
    fn invalid_dimensions_are_rejected() {
        let good = strip(1.0, 1.0, 0.1, 4.3);
        for bad in [0.0, -1.0, f64::NAN, f64::INFINITY] {
            assert_eq!(
                microstrip(Microstrip {
                    width_m: bad,
                    ..good
                }),
                Err(ImpedanceError::InvalidWidth)
            );
            assert_eq!(
                microstrip(Microstrip {
                    height_m: bad,
                    ..good
                }),
                Err(ImpedanceError::InvalidHeight)
            );
            assert_eq!(
                microstrip_pair(MicrostripPair {
                    line: good,
                    spacing_m: bad
                }),
                Err(ImpedanceError::InvalidSpacing)
            );
            assert_eq!(
                stripline_pair(StriplinePair {
                    line: buried(1.0, 1.0, 0.1, 4.3),
                    spacing_m: bad
                }),
                Err(ImpedanceError::InvalidSpacing)
            );
            assert_eq!(
                coplanar_waveguide(coplanar(1.0, bad, 1.0, CoplanarBacking::Air)),
                Err(ImpedanceError::InvalidSpacing)
            );
        }
        assert_eq!(
            microstrip(strip(1.0, 1.0, -0.1, 4.3)),
            Err(ImpedanceError::InvalidThickness)
        );
        assert_eq!(
            stripline(buried(1.0, 1.0, 1.0, 4.3)),
            Err(ImpedanceError::InvalidThickness)
        );
        assert_eq!(
            stripline(buried(1.0, 1.0, 0.1, 0.9)),
            Err(ImpedanceError::InvalidPermittivity)
        );
    }

    #[test]
    fn extreme_dimensions_never_return_a_non_finite_value() {
        let sizes = [f64::MIN_POSITIVE, 1e-9, 1.0, 1e9, f64::MAX];
        let check = |line: Result<LineImpedance, ImpedanceError>| match line {
            Ok(line) => assert!(line.impedance_ohm.is_finite() && line.impedance_ohm > 0.0),
            Err(error) => assert!(matches!(
                error,
                ImpedanceError::OutOfRange | ImpedanceError::InvalidThickness
            )),
        };
        for a in sizes {
            for b in sizes {
                for c in sizes {
                    check(microstrip(strip(a, b, c, 4.3)));
                    check(stripline(buried(a, b, c, 4.3)));
                    check(coplanar_waveguide(coplanar(a, c, b, CoplanarBacking::Air)));
                    check(coplanar_waveguide(coplanar(
                        a,
                        c,
                        b,
                        CoplanarBacking::GroundPlane,
                    )));
                    for thickness_m in [0.0, 1e-9] {
                        let line = strip(a, b, thickness_m, 4.3);
                        let pair = microstrip_pair(MicrostripPair { line, spacing_m: c });
                        check(pair.map(|pair| pair.odd));
                        let line = buried(a, b, thickness_m, 4.3);
                        let pair = stripline_pair(StriplinePair { line, spacing_m: c });
                        check(pair.map(|pair| pair.odd));
                    }
                }
            }
        }
    }
}
