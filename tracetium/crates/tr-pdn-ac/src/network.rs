use crate::error::{not_negative, positive, PdnAcError};
use crate::parts::{Capacitor, Regulator};
use crate::plane::{PlaneMatrix, PlanePair, Port};
use num_complex::Complex64;
use std::f64::consts::TAU;
use std::fmt;

/// Most ports (observation point, regulators, capacitors, design sites) of one problem.
pub const MAX_PORTS: usize = 512;
/// Most grid points of one sweep.
pub const MAX_POINTS: usize = 20_000;

/// What joins the components of the rail.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Spreading {
    /// A plane pair; every component sits at its own place.
    Planes(PlanePair),
    /// One node: places are ignored. `c_f` is a shunt capacitance of the copper, zero for none.
    Lumped { c_f: f64 },
}

/// A regulator and the via that connects it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PlacedRegulator {
    pub regulator: Regulator,
    pub port: Port,
}

/// A capacitor, the via that connects it and the inductance of that connection ([`crate::Mount`]).
#[derive(Debug, Clone, PartialEq)]
pub struct PlacedCapacitor {
    pub part: Capacitor,
    pub port: Port,
    pub mount_l_h: f64,
}

/// A supply rail seen from one point.
#[derive(Debug, Clone, PartialEq)]
pub struct Pdn {
    pub spreading: Spreading,
    /// Where the impedance is measured: the supply via of the load.
    pub observe: Port,
    pub regulators: Vec<PlacedRegulator>,
    pub capacitors: Vec<PlacedCapacitor>,
}

/// Frequencies of a sweep, logarithmically spaced, both ends included.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SweepRange {
    pub f_min_hz: f64,
    pub f_max_hz: f64,
    pub per_decade: u32,
}

impl SweepRange {
    /// The grid, ascending.
    pub fn frequencies(&self) -> Result<Vec<f64>, PdnAcError> {
        positive("lower frequency", self.f_min_hz)?;
        positive("upper frequency", self.f_max_hz)?;
        positive("points per decade", f64::from(self.per_decade))?;
        if self.f_max_hz <= self.f_min_hz {
            return Err(PdnAcError::EmptyRange {
                f_min_hz: self.f_min_hz,
                f_max_hz: self.f_max_hz,
            });
        }
        let decades = self.f_max_hz.log10() - self.f_min_hz.log10();
        let steps = (decades * f64::from(self.per_decade)).ceil().max(1.0) as usize;
        if steps >= MAX_POINTS {
            return Err(PdnAcError::TooLarge {
                what: "sweep points",
                count: steps + 1,
                max: MAX_POINTS,
            });
        }
        let ratio = (self.f_max_hz / self.f_min_hz).ln() / steps as f64;
        let mut f: Vec<f64> = (0..steps)
            .map(|i| self.f_min_hz * (ratio * i as f64).exp())
            .collect();
        f.push(self.f_max_hz);
        Ok(f)
    }
}

/// Kind of a local extremum of |Z|.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Extremum {
    /// Parallel resonance (antiresonance): |Z| has a maximum.
    Peak,
    /// Series resonance: |Z| has a minimum.
    Dip,
}

/// One point of a sweep.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ZPoint {
    pub f_hz: f64,
    pub z: Complex64,
    /// Set for the points inserted between the grid points at a resonance.
    pub extremum: Option<Extremum>,
}

/// A sweep reaches outside the range a relation is valid for (see [`crate::RELATIONS`]).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Caution {
    /// The dielectric is thicker than 1/20 of the wavelength above this frequency.
    PlanesTooFarApart { above_hz: f64 },
    /// A via is wider than 1/20 of the wavelength above this frequency.
    ViaTooWide { above_hz: f64 },
    /// Two vias are closer than 4 radii, or on the same spot (distance 0): the
    /// current no longer spreads evenly around them.
    ViasClose { distance_m: f64 },
}

impl fmt::Display for Caution {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Caution::PlanesTooFarApart { above_hz } => write!(
                f,
                "above {} the plane separation exceeds 1/20 of the wavelength, the plane model loses accuracy",
                hz(*above_hz)
            ),
            Caution::ViaTooWide { above_hz } => write!(
                f,
                "above {} a via is wider than 1/20 of the wavelength, the plane model loses accuracy",
                hz(*above_hz)
            ),
            Caution::ViasClose { distance_m } => write!(
                f,
                "two vias are only {:.3} mm apart, the current crowding between them is not modelled",
                distance_m * 1e3
            ),
        }
    }
}

/// Frequency with a prefix, for texts.
pub(crate) fn hz(f: f64) -> String {
    match f {
        f if f >= 1e9 => format!("{:.3} GHz", f / 1e9),
        f if f >= 1e6 => format!("{:.3} MHz", f / 1e6),
        f if f >= 1e3 => format!("{:.3} kHz", f / 1e3),
        f => format!("{f:.3} Hz"),
    }
}

/// Z(f) of a rail.
#[derive(Debug, Clone, PartialEq)]
pub struct Sweep {
    /// Ascending in frequency.
    pub points: Vec<ZPoint>,
    pub cautions: Vec<Caution>,
}

impl Sweep {
    /// The point with the largest |Z|.
    pub fn worst(&self) -> ZPoint {
        let mut worst = self.points[0];
        for p in &self.points {
            if p.z.norm() > worst.z.norm() {
                worst = *p;
            }
        }
        worst
    }

    /// Frequency bands (first and last point) with |Z| above `target_ohm`.
    pub fn bands_above(&self, target_ohm: f64) -> Vec<(f64, f64)> {
        let mut out: Vec<(f64, f64)> = Vec::new();
        let mut open = false;
        for p in &self.points {
            let above = p.z.norm() > target_ohm;
            if above && open {
                if let Some(band) = out.last_mut() {
                    band.1 = p.f_hz;
                }
            } else if above {
                out.push((p.f_hz, p.f_hz));
            }
            open = above;
        }
        out
    }
}

/// The network with its geometry sums done: impedances at any number of frequencies.
///
/// Port 0 is the observation point, then the regulators, the capacitors and the extra (design) ports. A lumped rail has
/// the single node 0.
pub(crate) struct Prepared<'a> {
    pdn: &'a Pdn,
    planes: Option<PlaneMatrix>,
    ports: usize,
}

impl Pdn {
    /// Impedance at one frequency.
    pub fn impedance(&self, f_hz: f64) -> Result<Complex64, PdnAcError> {
        positive("frequency", f_hz)?;
        Ok(self.prepare(&[])?.impedance(f_hz))
    }

    /// Impedance over a frequency range. Every local maximum and minimum of |Z| seen on the grid is located between
    /// its neighbours and added as a point of its own, so a resonance peak is not cut off by the grid. A resonance
    /// narrower than the grid step can still be missed: 50 points per decade resolve quality factors to about 20
    /// safely.
    pub fn sweep(&self, range: SweepRange) -> Result<Sweep, PdnAcError> {
        let points = self.prepare(&[])?.refined(&range.frequencies()?);
        Ok(self.swept(points, range))
    }

    /// [`Pdn::sweep`] that asks `stop` before every frequency and returns `None` once it says yes.
    pub fn sweep_unless(
        &self,
        range: SweepRange,
        stop: &dyn Fn() -> bool,
    ) -> Result<Option<Sweep>, PdnAcError> {
        let grid = range.frequencies()?;
        let points = self.prepare(&[])?.refined_unless(&grid, stop);
        Ok(points.map(|p| self.swept(p, range)))
    }

    fn swept(&self, points: Vec<ZPoint>, range: SweepRange) -> Sweep {
        Sweep {
            points,
            cautions: self.cautions(range.f_max_hz),
        }
    }

    pub(crate) fn prepare(&self, extra: &[Port]) -> Result<Prepared<'_>, PdnAcError> {
        for r in &self.regulators {
            r.regulator.check()?;
        }
        for c in &self.capacitors {
            c.part.check()?;
            not_negative("mounting inductance", c.mount_l_h)?;
        }
        let ports: Vec<Port> = std::iter::once(self.observe)
            .chain(self.regulators.iter().map(|r| r.port))
            .chain(self.capacitors.iter().map(|c| c.port))
            .chain(extra.iter().copied())
            .collect();
        if ports.len() > MAX_PORTS {
            return Err(PdnAcError::TooLarge {
                what: "ports",
                count: ports.len(),
                max: MAX_PORTS,
            });
        }
        let (planes, ports) = match self.spreading {
            Spreading::Planes(p) => {
                let n = ports.len();
                (Some(PlaneMatrix::new(p, ports)?), n)
            }
            Spreading::Lumped { c_f } => {
                not_negative("rail capacitance", c_f)?;
                if c_f == 0.0 && self.regulators.is_empty() && self.capacitors.is_empty() {
                    return Err(PdnAcError::NothingConnected);
                }
                (None, 1)
            }
        };
        Ok(Prepared {
            pdn: self,
            planes,
            ports,
        })
    }

    fn cautions(&self, f_max_hz: f64) -> Vec<Caution> {
        let Spreading::Planes(plane) = self.spreading else {
            return Vec::new();
        };
        let mut out = Vec::new();
        // f · λ(f) is the phase velocity
        let speed = plane.wavelength_m(1.0);
        let above_hz = speed / (20.0 * plane.separation_m);
        if above_hz < f_max_hz {
            out.push(Caution::PlanesTooFarApart { above_hz });
        }
        let ports: Vec<Port> = std::iter::once(self.observe)
            .chain(self.regulators.iter().map(|r| r.port))
            .chain(self.capacitors.iter().map(|c| c.port))
            .collect();
        let widest = ports.iter().fold(0.0, |w: f64, p| w.max(2.0 * p.radius_m));
        let above_hz = speed / (20.0 * widest);
        if above_hz < f_max_hz {
            out.push(Caution::ViaTooWide { above_hz });
        }
        let mut closest: Option<f64> = None;
        for (i, p) in ports.iter().enumerate() {
            for q in &ports[..i] {
                let d = (p.x_m - q.x_m).hypot(p.y_m - q.y_m);
                if d < 4.0 * p.radius_m.max(q.radius_m) {
                    closest = Some(closest.map_or(d, |c| c.min(d)));
                }
            }
        }
        if let Some(distance_m) = closest {
            out.push(Caution::ViasClose { distance_m });
        }
        out
    }
}

/// Row-major symmetric impedance matrix of the ports that are still of interest at one frequency.
#[derive(Clone)]
pub(crate) struct PortMatrix {
    pub(crate) n: usize,
    pub(crate) z: Vec<Complex64>,
}

impl PortMatrix {
    /// Impedance seen at port 0.
    pub(crate) fn seen(&self) -> Complex64 {
        self.z[0]
    }

    /// Impedance seen at port 0 once `branch` is connected to `port`.
    ///
    /// The denominator never vanishes: both terms are impedances of passive networks and the branch has a resistance.
    pub(crate) fn seen_with(&self, port: usize, branch: Complex64) -> Complex64 {
        let t = self.z[port];
        self.z[0] - t * t / (self.z[port * self.n + port] + branch)
    }

    /// Connects `branch` to `port`: Z' = Z − z_p z_pᵀ / (z_pp + branch).
    pub(crate) fn connect(&mut self, port: usize, branch: Complex64) {
        let n = self.n;
        let col: Vec<Complex64> = self.z[port * n..(port + 1) * n].to_vec();
        let g = 1.0 / (col[port] + branch);
        for (row, ci) in self.z.chunks_exact_mut(n).zip(&col) {
            let ci = ci * g;
            for (z, cj) in row.iter_mut().zip(&col) {
                *z -= ci * cj;
            }
        }
    }
}

impl Prepared<'_> {
    /// Port index of extra port `i`.
    pub(crate) fn extra_port(&self, i: usize) -> usize {
        match self.planes {
            Some(_) => 1 + self.pdn.regulators.len() + self.pdn.capacitors.len() + i,
            None => 0,
        }
    }

    /// Port matrix with every regulator and capacitor of the rail connected.
    pub(crate) fn matrix(&self, f_hz: f64) -> PortMatrix {
        let branches = self
            .pdn
            .regulators
            .iter()
            .map(|r| r.regulator.impedance(f_hz))
            .chain(
                self.pdn
                    .capacitors
                    .iter()
                    .map(|c| c.part.impedance(f_hz, c.mount_l_h)),
            );
        match (&self.planes, self.pdn.spreading) {
            (Some(planes), _) => {
                let mut m = PortMatrix {
                    n: self.ports,
                    z: planes.impedance(f_hz),
                };
                for (i, b) in branches.enumerate() {
                    m.connect(1 + i, b);
                }
                m
            }
            (None, spreading) => {
                let c_f = match spreading {
                    Spreading::Lumped { c_f } => c_f,
                    Spreading::Planes(_) => 0.0,
                };
                let y: Complex64 = Complex64::new(0.0, TAU * f_hz * c_f)
                    + branches.map(|b| 1.0 / b).sum::<Complex64>();
                PortMatrix {
                    n: 1,
                    z: vec![1.0 / y],
                }
            }
        }
    }

    pub(crate) fn impedance(&self, f_hz: f64) -> Complex64 {
        self.matrix(f_hz).seen()
    }

    /// The grid points plus every extremum of |Z| between them.
    pub(crate) fn refined(&self, grid: &[f64]) -> Vec<ZPoint> {
        // never stopped, so there is always an answer
        self.refined_unless(grid, &|| false).unwrap_or_default()
    }

    /// [`Prepared::refined`]; `None` once `stop` says yes.
    fn refined_unless(&self, grid: &[f64], stop: &dyn Fn() -> bool) -> Option<Vec<ZPoint>> {
        let mut plain: Vec<ZPoint> = Vec::with_capacity(grid.len());
        for &f_hz in grid {
            if stop() {
                return None;
            }
            plain.push(ZPoint {
                f_hz,
                z: self.impedance(f_hz),
                extremum: None,
            });
        }
        let mut out = plain.clone();
        for w in plain.windows(3) {
            let (l, m, r) = (w[0].z.norm(), w[1].z.norm(), w[2].z.norm());
            let kind = if m >= l && m > r {
                Extremum::Peak
            } else if m <= l && m < r {
                Extremum::Dip
            } else {
                continue;
            };
            if stop() {
                return None;
            }
            out.push(self.locate(kind, w[0].f_hz, w[2].f_hz));
        }
        out.sort_by(|a, b| a.f_hz.total_cmp(&b.f_hz));
        Some(out)
    }

    /// Golden-section search for the extremum of |Z| between two frequencies.
    fn locate(&self, kind: Extremum, lo_hz: f64, hi_hz: f64) -> ZPoint {
        const G: f64 = 0.618_033_988_749_894_9;
        let sign = match kind {
            Extremum::Peak => -1.0,
            Extremum::Dip => 1.0,
        };
        let eval = |x: f64| {
            let z = self.impedance(x.exp());
            (sign * z.norm(), x, z)
        };
        let (mut lo, mut hi) = (lo_hz.ln(), hi_hz.ln());
        let mut p = eval(hi - G * (hi - lo));
        let mut q = eval(lo + G * (hi - lo));
        for _ in 0..24 {
            if p.0 <= q.0 {
                hi = q.1;
                q = p;
                p = eval(hi - G * (hi - lo));
            } else {
                lo = p.1;
                p = q;
                q = eval(lo + G * (hi - lo));
            }
        }
        let best = if p.0 <= q.0 { p } else { q };
        ZPoint {
            f_hz: best.1.exp(),
            z: best.2,
            extremum: Some(kind),
        }
    }
}
