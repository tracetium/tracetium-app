//! Compares the answer of a solver with the expected values of a case.

use std::fmt;

use tr_pdn::{DcResult, LayerField, PdnError, ViolationKind};

use crate::problem::pin_ref;
use crate::{Case, DcModel, DeviceInput, ErrorReason, Expected, Model, Quantity};

/// A value of a solver that is missing or outside the tolerance of the case.
#[derive(Debug, Clone, PartialEq)]
pub struct Deviation {
    /// Case the value belongs to.
    pub case: String,
    /// What was compared.
    pub what: String,
    /// Expected and found value, or why there is none.
    pub detail: String,
}

impl fmt::Display for Deviation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}: {}", self.case, self.what, self.detail)
    }
}

impl Expected {
    /// `None` when the found value (real values: `im` = 0) is within the tolerance, else the reason it is not.
    pub fn deviation(&self, re: f64, im: f64) -> Option<String> {
        let (want_re, want_im, rel, abs) = match self {
            Self::Complex(e) => (e.re, e.im, e.rel_tol, 0.0),
            Self::Real(e) => (e.value, 0.0, e.rel_tol, e.abs_tol),
            Self::Error(e) => return Some(format!("a value, but one of {:?} expected", e.error)),
        };
        let off = (re - want_re).hypot(im - want_im);
        let tol = rel * want_re.hypot(want_im) + abs;
        // negated on purpose: NaN is a deviation
        let ok = off <= tol;
        (!ok)
            .then(|| format!("found {re:e} {im:+e}j, expected {want_re:e} {want_im:+e}j ± {tol:e}"))
    }
}

/// Every deviation of a DC result from the case; empty = the solver passes the case.
pub fn compare_dc(case: &Case, result: &DcResult) -> Vec<Deviation> {
    let deviation = |what: String, detail: String| Deviation {
        case: case.id.clone(),
        what,
        detail,
    };
    let Model::Dc(model) = &case.model else {
        return vec![deviation("model".into(), "not a DC case".into())];
    };
    let mut out = Vec::new();
    for e in &case.expected {
        let quantity = match e {
            Expected::Real(v) => &v.quantity,
            Expected::Complex(v) => &v.quantity,
            Expected::Error(x) => {
                out.push(deviation(
                    "error".into(),
                    format!("solved, but one of {:?} expected", x.error),
                ));
                continue;
            }
        };
        let detail = match measure(model, result, quantity) {
            Some(v) => e.deviation(v, 0.0),
            None => Some("not in the result".into()),
        };
        out.extend(detail.map(|d| deviation(format!("{quantity:?}"), d)));
    }
    out
}

/// `None` when the solver refused the case for a reason the case accepts, else the deviation.
pub fn compare_error(case: &Case, error: &PdnError) -> Option<Deviation> {
    let reason = match error {
        PdnError::Disconnected { .. } => Some(ErrorReason::Disconnected),
        PdnError::NoReturnPath { .. } => Some(ErrorReason::NoReturnPath),
        PdnError::MissingData { .. } => Some(ErrorReason::MissingData),
        PdnError::InvalidInput { .. } => Some(ErrorReason::InvalidInput),
        _ => None,
    };
    let accepted = case
        .expected
        .iter()
        .any(|e| matches!(e, Expected::Error(x) if reason.is_some_and(|r| x.error.contains(&r))));
    (!accepted).then(|| Deviation {
        case: case.id.clone(),
        what: "error".into(),
        detail: format!("unexpected error: {error}"),
    })
}

fn measure(model: &DcModel, result: &DcResult, quantity: &Quantity) -> Option<f64> {
    let solved = |pin: &str| {
        let p = pin_ref(pin);
        result.pins.iter().find(|r| r.pin == p)
    };
    let voltage = |pin: &str| solved(pin).map(|r| r.voltage);
    let current = |pin: &str| solved(pin).map(|r| r.current);
    match quantity {
        Quantity::VoltageBetween { plus, minus } => Some(voltage(plus)? - voltage(minus)?),
        Quantity::VoltageAt { pin } => voltage(pin),
        Quantity::PinCurrent { pin } => current(pin),
        Quantity::RailWorstDrop { net } => {
            let rail = result.rails.iter().find(|r| r.net.0 == *net)?;
            Some(rail.worst_drop)
        }
        Quantity::DropOverLimit { nets } => {
            let over = result
                .violations
                .iter()
                .any(|v| v.kind == ViolationKind::VoltageDrop && nets.contains(&v.at.net.0));
            Some(f64::from(u8::from(over)))
        }
        Quantity::AssumptionReported { code } => {
            let listed = result.assumptions.iter().any(|a| a.code == *code);
            Some(f64::from(u8::from(listed)))
        }
        Quantity::CurrentDensityAt { layer, at } => result
            .fields
            .iter()
            .filter(|f| f.layer.0 == *layer)
            .find_map(|f| density_at(f, *at)),
        Quantity::CopperPower { net } => copper_power(model, result, net),
        Quantity::BarrelCurrent { barrel } => {
            let b = result.barrels.iter().find(|b| b.id == *barrel)?;
            Some(b.current)
        }
        Quantity::DeviceInputCurrent { device } => {
            let input = model.devices.iter().find_map(|d| match d {
                DeviceInput::Regulator { id, input, .. } if id == device => Some(input),
                _ => None,
            })?;
            input.iter().map(|pin| current(pin)).sum()
        }
        _ => None,
    }
}

/// Corners of triangle `k`, `None` when the mesh refers to a node it does not have.
fn corners(f: &LayerField, k: usize) -> Option<[[f64; 2]; 3]> {
    let node = |i: u32| {
        let p = f.nodes.get(usize::try_from(i).ok()?)?;
        Some([p.x, p.y])
    };
    let [a, b, c] = *f.triangles.get(k)?;
    Some([node(a)?, node(b)?, node(c)?])
}

/// Twice the signed area of a triangle.
fn cross(a: [f64; 2], b: [f64; 2], c: [f64; 2]) -> f64 {
    (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])
}

/// Mean magnitude of the current density over the triangles that hold the point (several on a shared edge or node).
fn density_at(f: &LayerField, at: [f64; 2]) -> Option<f64> {
    let mut sum = 0.0;
    let mut count = 0.0;
    for (k, j) in f.current_density.iter().enumerate() {
        let [a, b, c] = corners(f, k)?;
        let slack = -1e-9 * cross(a, b, c).abs();
        let area = cross(a, b, c).signum();
        if [cross(a, b, at), cross(b, c, at), cross(c, a, at)]
            .iter()
            .all(|s| s * area >= slack)
        {
            sum += j[0].hypot(j[1]);
            count += 1.0;
        }
    }
    (count > 0.0).then(|| sum / count)
}

/// Heat in the sheets of a net from the solved field: sum of J² / sigma times the volume of each triangle.
fn copper_power(model: &DcModel, result: &DcResult, net: &str) -> Option<f64> {
    let m = &model.material;
    let sigma = m.sigma_20_s_per_m / (1.0 + m.alpha_per_k * (m.temp_c - 20.0));
    let mut power = None;
    for f in result.fields.iter().filter(|f| f.net.0 == net) {
        let layer = model.layers.iter().find(|l| l.index == f.layer.0)?;
        for (k, j) in f.current_density.iter().enumerate() {
            let [a, b, c] = corners(f, k)?;
            let volume = cross(a, b, c).abs() / 2.0 * layer.thickness_m;
            *power.get_or_insert(0.0) += (j[0] * j[0] + j[1] * j[1]) / sigma * volume;
        }
    }
    power
}
