//! Impedance matrix of a rectangular plane pair with open edges (cavity model).
//!
//! With Z_s = jωμ₀d + 2·Z_foil (series impedance per square), Y_p = jωε₀ε_r(1 − j·tan δ)/d (admittance per area) and
//! ports of width w along x:
//!
//! ```text
//! Z_ij = Z_s/(ab) · Σ_m Σ_n ε_m ε_n X_m(i) X_m(j) cos(nπy_i/b) cos(nπy_j/b) / ((mπ/a)² + (nπ/b)² + Z_s Y_p)
//! X_m(i) = cos(mπx_i/a) · sin(mπw_i/2a) / (mπw_i/2a),   ε_0 = 1, ε_{m>0} = 2
//! ```
//!
//! The sum over n has a closed form (Fourier series of cosh). With κ² = (mπ/a)² + Z_s Y_p it is
//! b·(cosh κ(b − |y_i − y_j|) + cosh κ(b − y_i − y_j)) / (2κ sinh κb). For modes with (mπ/a)² far above |Z_s Y_p| κ no
//! longer depends on the frequency, so that part is summed once per port pair and reused for every frequency.

use crate::error::{not_negative, positive, PdnAcError};
use crate::{EPS_0, MU_0};
use num_complex::Complex64;
use std::f64::consts::{PI, TAU};

/// A supply / ground plane pair: a rectangle from (0, 0) to (`a_m`, `b_m`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PlanePair {
    pub a_m: f64,
    pub b_m: f64,
    /// Dielectric thickness between the planes.
    pub separation_m: f64,
    /// Relative permittivity of the dielectric.
    pub eps_r: f64,
    pub loss_tangent: f64,
    /// Copper thickness of each plane.
    pub copper_m: f64,
    /// Copper conductivity (S/m) at the operating temperature.
    pub sigma_s_per_m: f64,
}

/// The via that crosses the dielectric of the plane pair: where a component is connected to the planes.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Port {
    pub x_m: f64,
    pub y_m: f64,
    pub radius_m: f64,
}

impl Port {
    /// Width of the straight line source with the same self geometric mean distance as the round via:
    /// w·e^(−3/2) = r.
    pub(crate) fn width_m(&self) -> f64 {
        self.radius_m * 1.5f64.exp()
    }
}

impl PlanePair {
    pub(crate) fn check(&self) -> Result<(), PdnAcError> {
        positive("plane width", self.a_m)?;
        positive("plane height", self.b_m)?;
        positive("plane separation", self.separation_m)?;
        positive("relative permittivity", self.eps_r)?;
        not_negative("loss tangent", self.loss_tangent)?;
        positive("plane copper thickness", self.copper_m)?;
        positive("copper conductivity", self.sigma_s_per_m)?;
        Ok(())
    }

    /// Static capacitance ε₀ε_r·ab/d, without fringing at the edges.
    pub fn capacitance_f(&self) -> f64 {
        EPS_0 * self.eps_r * self.a_m * self.b_m / self.separation_m
    }

    /// Lossless resonance of mode (m, n): c/(2√ε_r) · √((m/a)² + (n/b)²).
    pub fn mode_hz(&self, m: u32, n: u32) -> f64 {
        let k = (f64::from(m) / self.a_m).hypot(f64::from(n) / self.b_m);
        k / (2.0 * (MU_0 * EPS_0 * self.eps_r).sqrt())
    }

    /// Wavelength in the dielectric.
    pub(crate) fn wavelength_m(&self, f_hz: f64) -> f64 {
        1.0 / (f_hz * (MU_0 * EPS_0 * self.eps_r).sqrt())
    }

    /// Series impedance per square of the pair: magnetic field in the dielectric plus both foils.
    pub(crate) fn series(&self, f_hz: f64) -> Complex64 {
        let w = TAU * f_hz;
        Complex64::new(0.0, w * MU_0 * self.separation_m) + 2.0 * self.foil(w)
    }

    /// Internal impedance per square of one foil with the field on one side: γ/σ · coth(γt), γ = (1 + j)/δ.
    fn foil(&self, w: f64) -> Complex64 {
        let inv_delta = (w * MU_0 * self.sigma_s_per_m / 2.0).sqrt();
        let g = Complex64::new(inv_delta, inv_delta);
        // coth x = (1 + e^-2x) / (1 - e^-2x)
        let x2 = -2.0 * g * self.copper_m;
        let em1 = expm1(x2);
        g / self.sigma_s_per_m * (2.0 + em1) / -em1
    }

    /// Admittance per area of the dielectric.
    pub(crate) fn shunt(&self, f_hz: f64) -> Complex64 {
        let b = TAU * f_hz * EPS_0 * self.eps_r / self.separation_m;
        Complex64::new(b * self.loss_tangent, b)
    }
}

/// e^z − 1 without cancellation for small z.
fn expm1(z: Complex64) -> Complex64 {
    let half = (z.im / 2.0).sin();
    let ex = z.re.exp_m1();
    Complex64::new(ex * z.im.cos() - 2.0 * half * half, (ex + 1.0) * z.im.sin())
}

/// The sum over n divided by b: (cosh κ(b − |Δ|) + cosh κ(b − Σ)) / (2κ sinh κb).
fn inner_sum(kappa: Complex64, b: f64, diff: f64, sum: f64) -> Complex64 {
    let num = (-kappa * diff).exp()
        + (-kappa * (2.0 * b - diff)).exp()
        + (-kappa * sum).exp()
        + (-kappa * (2.0 * b - sum)).exp();
    num / (2.0 * kappa * -expm1(-2.0 * kappa * b))
}

/// [`inner_sum`] for real κ.
fn inner_sum_static(k: f64, b: f64, diff: f64, sum: f64) -> f64 {
    let num = (-k * diff).exp()
        + (-k * (2.0 * b - diff)).exp()
        + (-k * sum).exp()
        + (-k * (2.0 * b - sum)).exp();
    num / (2.0 * k * -(-2.0 * k * b).exp_m1())
}

fn sinc(x: f64) -> f64 {
    if x == 0.0 {
        1.0
    } else {
        x.sin() / x
    }
}

/// Upper bound of the static series: reached only for vias thousands of times smaller than the board.
const MAX_STATIC_MODES: usize = 200_000;

/// The plane pair with its ports and the frequency-independent part of the sums.
#[derive(Debug, Clone)]
pub(crate) struct PlaneMatrix {
    plane: PlanePair,
    ports: Vec<Port>,
    /// Row-major symmetric matrix of the static sums over m ≥ 1.
    fixed: Vec<f64>,
}

impl PlaneMatrix {
    pub(crate) fn new(plane: PlanePair, ports: Vec<Port>) -> Result<PlaneMatrix, PdnAcError> {
        plane.check()?;
        for p in &ports {
            positive("via radius", p.radius_m)?;
            // along x the equivalent line source is wider than the via and has to fit as well
            let half = p.width_m() / 2.0;
            let inside = p.x_m - half >= 0.0
                && p.x_m + half <= plane.a_m
                && p.y_m - p.radius_m >= 0.0
                && p.y_m + p.radius_m <= plane.b_m;
            if !inside {
                return Err(PdnAcError::PortOffPlane {
                    x_m: p.x_m,
                    y_m: p.y_m,
                });
            }
        }
        let n = ports.len();
        let mut fixed = vec![0.0; n * n];
        for i in 0..n {
            for j in i..n {
                let s = static_sum(&plane, &ports[i], &ports[j]);
                fixed[i * n + j] = s;
                fixed[j * n + i] = s;
            }
        }
        Ok(PlaneMatrix {
            plane,
            ports,
            fixed,
        })
    }

    /// Row-major impedance matrix of the ports.
    pub(crate) fn impedance(&self, f_hz: f64) -> Vec<Complex64> {
        let (a, b) = (self.plane.a_m, self.plane.b_m);
        let zs = self.plane.series(f_hz);
        let q = zs * self.plane.shunt(f_hz);
        // beyond this mode |q| is below 1/400 of (mπ/a)² and the static sum holds to a few 1e-4
        let modes = 12 + (20.0 * a / PI * q.norm().sqrt()).ceil() as usize;
        let n = self.ports.len();
        let kappa: Vec<(f64, Complex64)> = (0..=modes)
            .map(|m| {
                let kx = m as f64 * PI / a;
                (kx, (kx * kx + q).sqrt())
            })
            .collect();
        let shape: Vec<f64> = self
            .ports
            .iter()
            .flat_map(|p| kappa.iter().map(|&(kx, _)| mode_shape(p, kx)))
            .collect();
        let row = modes + 1;
        let mut z = vec![Complex64::default(); n * n];
        for i in 0..n {
            for j in i..n {
                let (diff, sum) = spans(&self.ports[i], &self.ports[j]);
                let mut s = inner_sum(kappa[0].1, b, diff, sum) + self.fixed[i * n + j];
                for m in 1..=modes {
                    let (kx, k) = kappa[m];
                    let x = shape[i * row + m] * shape[j * row + m];
                    s +=
                        2.0 * x * (inner_sum(k, b, diff, sum) - inner_sum_static(kx, b, diff, sum));
                }
                let v = zs / a * s;
                z[i * n + j] = v;
                z[j * n + i] = v;
            }
        }
        z
    }
}

fn spans(p: &Port, q: &Port) -> (f64, f64) {
    ((p.y_m - q.y_m).abs(), p.y_m + q.y_m)
}

fn mode_shape(p: &Port, kx: f64) -> f64 {
    (kx * p.x_m).cos() * sinc(kx * p.width_m() / 2.0)
}

fn static_sum(plane: &PlanePair, p: &Port, q: &Port) -> f64 {
    let (diff, sum) = spans(p, q);
    // two exits: the terms decay as e^(−kΔ) for ports apart in y and as 1/m³ once the port width is resolved
    let widest = p.width_m().max(q.width_m());
    let resolved = 120.0 * plane.a_m / (PI * widest);
    let last = (resolved.ceil() as usize).clamp(1, MAX_STATIC_MODES);
    let mut s = 0.0;
    for m in 1..=last {
        let kx = m as f64 * PI / plane.a_m;
        if kx * diff > 35.0 {
            break;
        }
        s += 2.0
            * mode_shape(p, kx)
            * mode_shape(q, kx)
            * inner_sum_static(kx, plane.b_m, diff, sum);
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plane() -> PlanePair {
        PlanePair {
            a_m: 0.1,
            b_m: 0.08,
            separation_m: 1e-4,
            eps_r: 4.3,
            loss_tangent: 0.02,
            copper_m: 35e-6,
            sigma_s_per_m: 5.8e7,
        }
    }

    /// The plain double sum of the module documentation.
    fn double_sum(
        p: &PlanePair,
        i: &Port,
        j: &Port,
        f: f64,
        m_max: usize,
        n_max: usize,
    ) -> Complex64 {
        let zs = p.series(f);
        let q = zs * p.shunt(f);
        let eps = |k: usize| if k == 0 { 1.0 } else { 2.0 };
        let mut s = Complex64::default();
        for m in 0..=m_max {
            let kx = m as f64 * PI / p.a_m;
            let x = eps(m) * mode_shape(i, kx) * mode_shape(j, kx);
            for n in 0..=n_max {
                let ky = n as f64 * PI / p.b_m;
                s += x * eps(n) * (ky * i.y_m).cos() * (ky * j.y_m).cos() / (kx * kx + ky * ky + q);
            }
            // mean of the rest of the series over n, which only ports at the same y do not average out
            if i.y_m == j.y_m {
                s += x * p.b_m * p.b_m / (PI * PI * (n_max as f64 + 0.5));
            }
        }
        zs / (p.a_m * p.b_m) * s
    }

    #[test]
    fn the_fast_sum_equals_the_plain_double_sum() {
        let p = plane();
        let ports = vec![
            Port {
                x_m: 0.031,
                y_m: 0.027,
                radius_m: 1e-3,
            },
            Port {
                x_m: 0.072,
                y_m: 0.055,
                radius_m: 1e-3,
            },
            Port {
                x_m: 0.052,
                y_m: 0.027,
                radius_m: 1e-3,
            },
        ];
        let m = PlaneMatrix::new(p, ports.clone()).unwrap();
        for f in [1e5, 1e7, 3e8, 0.93e9, 2.4e9] {
            let z = m.impedance(f);
            for (i, j) in [(0, 0), (0, 1), (0, 2), (1, 1)] {
                let want = double_sum(&p, &ports[i], &ports[j], f, 1000, 3000);
                let got = z[i * 3 + j];
                let rel = (got - want).norm() / want.norm();
                assert!(
                    rel < 1e-3,
                    "f {f} ports {i}{j}: {got} vs {want} ({rel:.1e})"
                );
            }
        }
    }

    #[test]
    fn a_thin_foil_is_its_sheet_resistance_and_a_thick_one_the_skin_depth_formula() {
        let mut p = plane();
        p.copper_m = 1e-6;
        let thin = p.foil(TAU * 1e3);
        assert!((thin.re * 5.8e7 * 1e-6 - 1.0).abs() < 1e-9 && thin.im.abs() < 1e-6 * thin.re);
        p.copper_m = 1e-3;
        let w = TAU * 1e8;
        let rs = (w * MU_0 / (2.0 * 5.8e7)).sqrt();
        let thick = p.foil(w);
        assert!((thick - Complex64::new(rs, rs)).norm() < 1e-9 * rs);
    }
}
