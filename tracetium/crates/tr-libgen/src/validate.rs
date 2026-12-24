//! Checked entry points of the land maths: [`try_land`] and [`try_generate`] reject dimensions that cannot describe a
//! package (zero, negative, NaN / infinite, larger than [`MAX_DIM`], a smallest value above the largest, terminals
//! longer than half the span) and results that are not a usable pad (zero / negative / non-finite size or position)
//! with a [`DimError`] instead of returning negative or infinite geometry. [`land`] and [`generate`] stay unchecked
//! (the reference oracle tests feed them exactly what the reference wizard was given).
//! Dual-row and quad pin counts must be in `1..=MAX_PINS`; quad counts must also be divisible by four.
//! An explicit dual-row position list has exactly one unique entry per pin, each in `1..=2 * pins`.
//! Dual-row checks report zero pins, excessive pins, an empty list, an out-of-range position,
//! wrong list cardinality, then a duplicate, in that order, before checking dimensions.

use crate::{
    generate, land, Density, FilletFamily, GenFootprint, Land, LandKind, Package, Profile, Range,
};
use std::collections::HashSet;
use std::fmt;

/// Largest accepted package dimension (mm). A land pattern larger than one metre is not a footprint; the bound also
/// keeps every derived coordinate far inside the integer coordinate range of a library footprint.
pub const MAX_DIM: f64 = 1000.0;

/// Largest accepted pin count. The biggest real dual-row / quad package has a few hundred leads and the IPC wizard
/// caps its input at 1000 pins, so 10_000 is ten times headroom; it also keeps every derived count (pad count, frame,
/// rows, the quad `pins + 1` capacity) far inside `usize` and every allocation small, so the checked entry points stay
/// abort-free before [`try_generate`] re-rejects too-large coordinates.
pub const MAX_PINS: usize = 10_000;

/// Why a package description or its land maths was rejected.
#[derive(Debug, Clone, PartialEq)]
pub enum DimError {
    /// A dimension is NaN or infinite.
    NotFinite { what: &'static str, value: f64 },
    /// A dimension that must be positive is zero or negative.
    NotPositive { what: &'static str, value: f64 },
    /// A dimension that may be zero (height above the board, standoff) is negative.
    Negative { what: &'static str, value: f64 },
    /// A dimension is larger than [`MAX_DIM`].
    TooLarge { what: &'static str, value: f64 },
    /// The smallest value of a dimension is above its largest one (only in a [`Range`] made without [`Range::new`]).
    Reversed {
        what: &'static str,
        min: f64,
        max: f64,
    },
    /// Two terminals of maximum length `terminal` do not fit into the minimum span `span`.
    TerminalsOverlap { span: f64, terminal: f64 },
    /// A zero pin count or one above [`MAX_PINS`], a quad count not divisible by four, or an empty
    /// position list, an entry outside `1..=2 * pins`, or a list whose length differs from the pin count.
    BadPins { what: &'static str, pins: usize },
    /// A position in the list appears more than once.
    Duplicate { what: &'static str, value: usize },
    /// The maths produced a pad dimension or position that is zero, negative or not finite.
    BadResult { what: &'static str, value: f64 },
}

impl fmt::Display for DimError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            DimError::NotFinite { what, value } => {
                write!(f, "{what} is not a finite number ({value})")
            }
            DimError::NotPositive { what, value } => {
                write!(f, "{what} must be greater than 0 mm (is {value} mm)")
            }
            DimError::Negative { what, value } => {
                write!(f, "{what} must not be negative (is {value} mm)")
            }
            DimError::TooLarge { what, value } => {
                write!(f, "{what} is larger than {MAX_DIM} mm (is {value} mm)")
            }
            DimError::Reversed { what, min, max } => write!(
                f,
                "{what}: the smallest value {min} mm is above the largest {max} mm"
            ),
            DimError::TerminalsOverlap { span, terminal } => write!(
                f,
                "two terminals of {terminal} mm do not fit into the span of {span} mm"
            ),
            DimError::BadPins { what, pins } => {
                write!(f, "{what}: {pins} does not fit the package")
            }
            DimError::Duplicate { what, value } => {
                write!(f, "{what} {value} appears more than once")
            }
            DimError::BadResult { what, value } => {
                write!(f, "the dimensions give an unusable {what} ({value} mm)")
            }
        }
    }
}

impl std::error::Error for DimError {}

fn finite(what: &'static str, v: f64) -> Result<f64, DimError> {
    if !v.is_finite() {
        return Err(DimError::NotFinite { what, value: v });
    }
    if v.abs() > MAX_DIM {
        return Err(DimError::TooLarge { what, value: v });
    }
    Ok(v)
}

fn positive(what: &'static str, v: f64) -> Result<(), DimError> {
    if finite(what, v)? <= 0.0 {
        return Err(DimError::NotPositive { what, value: v });
    }
    Ok(())
}

fn non_negative(what: &'static str, v: f64) -> Result<(), DimError> {
    if finite(what, v)? < 0.0 {
        return Err(DimError::Negative { what, value: v });
    }
    Ok(())
}

fn positive_range(what: &'static str, r: Range) -> Result<(), DimError> {
    positive(what, r.min)?;
    positive(what, r.max)?;
    in_order(what, r)
}

/// A reversed range would enter the land maths as a negative tolerance.
fn in_order(what: &'static str, r: Range) -> Result<(), DimError> {
    if r.min > r.max {
        return Err(DimError::Reversed {
            what,
            min: r.min,
            max: r.max,
        });
    }
    Ok(())
}

fn non_negative_range(what: &'static str, r: Range) -> Result<(), DimError> {
    non_negative(what, r.min)?;
    non_negative(what, r.max)?;
    in_order(what, r)
}

fn terminals_fit(span: Range, terminal: Range) -> Result<(), DimError> {
    if 2.0 * terminal.max >= span.min {
        return Err(DimError::TerminalsOverlap {
            span: span.min,
            terminal: terminal.max,
        });
    }
    Ok(())
}

fn usable(what: &'static str, v: f64) -> Result<(), DimError> {
    if !v.is_finite() || v <= 0.0 || v > MAX_DIM {
        return Err(DimError::BadResult { what, value: v });
    }
    Ok(())
}

fn coordinate(what: &'static str, v: f64) -> Result<(), DimError> {
    if !v.is_finite() || v.abs() > MAX_DIM {
        return Err(DimError::BadResult { what, value: v });
    }
    Ok(())
}

/// Checks the input dimensions of a package (see the module text for the rules).
pub fn validate_package(pkg: &Package) -> Result<(), DimError> {
    match pkg {
        Package::Chip { l, w, t, h, .. } => {
            positive_range("Body length L", *l)?;
            positive_range("Body width W", *w)?;
            positive_range("Terminal length T", *t)?;
            non_negative_range("Height H", *h)?;
            terminals_fit(*l, *t)
        }
        Package::Melf { l, d, t, .. } => {
            positive_range("Body length L", *l)?;
            positive_range("Diameter D", *d)?;
            positive_range("Terminal length T", *t)?;
            terminals_fit(*l, *t)
        }
        Package::DualRow {
            pins,
            pitch,
            span,
            foot,
            lead,
            body_len,
            body_wid,
            h,
            standoff,
            positions,
            ..
        } => {
            if *pins == 0 {
                return Err(DimError::BadPins {
                    what: "Pins",
                    pins: *pins,
                });
            }
            if *pins > MAX_PINS {
                return Err(DimError::BadPins {
                    what: "Pins",
                    pins: *pins,
                });
            }
            // Positions name places in the 2 × pins frame (SOT-23-3 = 1, 3, 5), so a value may exceed pins.
            // Require exactly one entry per pin, all in 1..=2 * pins with no repeats.
            // Preserve error order: empty, range, cardinality, duplicate.
            if let Some(p) = positions {
                if p.is_empty() {
                    return Err(DimError::BadPins {
                        what: "Pin positions",
                        pins: 0,
                    });
                }
                if let Some(&bad) = p.iter().find(|&&i| i == 0 || i > pins.saturating_mul(2)) {
                    return Err(DimError::BadPins {
                        what: "Pin position",
                        pins: bad,
                    });
                }
                if p.len() != *pins {
                    return Err(DimError::BadPins {
                        what: "Pin positions",
                        pins: p.len(),
                    });
                }
                let mut seen = HashSet::new();
                for &i in p {
                    if !seen.insert(i) {
                        return Err(DimError::Duplicate {
                            what: "Pin position",
                            value: i,
                        });
                    }
                }
            }
            positive("Pitch", *pitch)?;
            positive_range("Lead span E", *span)?;
            positive_range("Foot length L", *foot)?;
            positive_range("Lead width b", *lead)?;
            positive_range("Body length D", *body_len)?;
            positive_range("Body width E1", *body_wid)?;
            non_negative_range("Height H", *h)?;
            non_negative("Standoff A1", *standoff)?;
            terminals_fit(*span, *foot)
        }
        Package::Quad {
            pins,
            pitch,
            span,
            foot,
            lead,
            body,
            h,
            standoff,
            ep,
            ..
        } => {
            if *pins == 0 || pins % 4 != 0 || *pins > MAX_PINS {
                return Err(DimError::BadPins {
                    what: "Pins",
                    pins: *pins,
                });
            }
            positive("Pitch", *pitch)?;
            positive_range("Lead span E", *span)?;
            positive_range("Foot length L", *foot)?;
            positive_range("Lead width b", *lead)?;
            positive_range("Body D", *body)?;
            non_negative_range("Height H", *h)?;
            non_negative("Standoff A1", *standoff)?;
            if let Some((x, y)) = ep {
                positive("Exposed pad X", *x)?;
                positive("Exposed pad Y", *y)?;
            }
            terminals_fit(*span, *foot)
        }
    }
}

fn check_land(ld: &Land) -> Result<(), DimError> {
    let (z, g, x) = ld.raw;
    coordinate("Z", z)?;
    coordinate("G", g)?;
    coordinate("X", x)?;
    usable("Z", ld.z)?;
    usable("pad length", ld.pad_length())?;
    usable("pad width X", ld.x)
}

/// [`land`] with its inputs and result checked: terminal span / length / width positive, finite and at most
/// [`MAX_DIM`], two terminals shorter than the span, `pitch` (if any) positive; the rounded pad length and width must
/// come out positive and finite.
#[allow(clippy::too_many_arguments)]
pub fn try_land(
    l: Range,
    t: Range,
    w: Range,
    kind: LandKind,
    family: FilletFamily,
    d: Density,
    pitch: Option<f64>,
    profile: Profile,
) -> Result<Land, DimError> {
    positive_range("Terminal span L", l)?;
    positive_range("Terminal length T", t)?;
    positive_range("Terminal width W", w)?;
    if let Some(p) = pitch {
        positive("Pitch", p)?;
    }
    terminals_fit(l, t)?;
    let ld = land(l, t, w, kind, family, d, pitch, profile);
    check_land(&ld)?;
    Ok(ld)
}

/// [`generate`] with [`validate_package`] before and a result check after: the land and every pad (size, position,
/// paste opening) must be finite, pad sizes positive.
pub fn try_generate(
    pkg: &Package,
    d: Density,
    profile: Profile,
    name: Option<&str>,
) -> Result<GenFootprint, DimError> {
    validate_package(pkg)?;
    let fp = generate(pkg, d, profile, name);
    check_land(&fp.land)?;
    for p in &fp.pads {
        usable("pad size", p.size_x)?;
        usable("pad size", p.size_y)?;
        coordinate("pad position", p.x)?;
        coordinate("pad position", p.y)?;
        if let Some(e) = p.paste {
            coordinate("paste expansion", e)?;
        }
    }
    Ok(fp)
}
