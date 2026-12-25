//! Decoupling capacitor proposal: greedy choice of part and site, then removal of what turned out unnecessary.
//!
//! Penalty of a network = Σ over the frequency grid of ln²(|Z| / target) where |Z| is above the target. Each step
//! connects the part and site that lower the penalty most. An antiresonance can make every single addition look bad, so
//! up to [`PLATEAU`] steps without improvement are allowed and taken back when they lead nowhere. The verdict always
//! comes from a sweep with located resonances, not from the grid.

use crate::error::{not_negative, positive, PdnAcError};
use crate::network::{hz, Pdn, PlacedCapacitor, PortMatrix, Sweep, SweepRange, ZPoint};
use crate::parts::Capacitor;
use crate::plane::Port;
use std::fmt;

/// Most capacitors one design may add.
pub const MAX_ADDED: usize = 256;
/// Fewest grid points per decade of a design: on a coarser grid the search can miss a solution that a finer one
/// finds.
pub const MIN_PER_DECADE: u32 = 30;
/// Steps without improvement before the search gives up.
const PLATEAU: usize = 3;
/// Rounds of adding the resonances found between the grid points to the grid.
const ROUNDS: usize = 8;
/// Most stored matrix entries (ports² × frequencies), 256 MB.
const MAX_ENTRIES: usize = 16_000_000;

/// A free place for one capacitor.
#[derive(Debug, Clone, PartialEq)]
pub struct Site {
    /// Name shown in reports.
    pub name: String,
    pub port: Port,
    /// Inductance of the connection, see [`crate::Mount`].
    pub mount_l_h: f64,
}

/// What the design works with.
#[derive(Debug, Clone, PartialEq)]
pub struct DesignInput {
    /// The rail as it is; its capacitors stay.
    pub pdn: Pdn,
    pub target_ohm: f64,
    /// Where the target applies. The impedance outside is not looked at. Fewer than [`MIN_PER_DECADE`] points per
    /// decade are raised to that number.
    pub range: SweepRange,
    /// Parts to choose from.
    pub parts: Vec<Capacitor>,
    /// Places to choose from, one capacitor each.
    pub sites: Vec<Site>,
    /// Most capacitors to add.
    pub max_added: usize,
}

/// One added capacitor and why.
#[derive(Debug, Clone, PartialEq)]
pub struct Step {
    /// Index into [`DesignInput::parts`].
    pub part: usize,
    /// Index into [`DesignInput::sites`].
    pub site: usize,
    pub part_name: String,
    pub site_name: String,
    /// Series resonance of the part with its connection.
    pub resonance_hz: f64,
    /// Where |Z| was furthest above the target before this step, and the ratio |Z| / target there.
    pub worst_before: (f64, f64),
    /// The same after the step (the largest ratio, also when it is below 1).
    pub worst_after: (f64, f64),
}

impl fmt::Display for Step {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{} at {} (resonance {}): |Z| was {:.2}x the target at {}, now at most {:.2}x at {}",
            self.part_name,
            self.site_name,
            hz(self.resonance_hz),
            self.worst_before.1,
            hz(self.worst_before.0),
            self.worst_after.1,
            hz(self.worst_after.0),
        )
    }
}

/// A capacitor that an earlier step added and later ones made unnecessary.
#[derive(Debug, Clone, PartialEq)]
pub struct Removal {
    pub part_name: String,
    pub site_name: String,
}

/// The proposal.
#[derive(Debug, Clone, PartialEq)]
pub struct Design {
    /// |Z| stays at or below the target over the whole range, resonances included. `false` means that this search
    /// found no solution, not that there is none.
    pub met: bool,
    /// The capacitors to add, in the order they were chosen.
    pub added: Vec<Step>,
    pub removed: Vec<Removal>,
    /// Number of added capacitors per part, in the order of [`DesignInput::parts`].
    pub count_per_part: Vec<usize>,
    /// The rail without and with the added capacitors.
    pub before: Sweep,
    pub after: Sweep,
    /// From this frequency up the target is missed even with an ideal short circuit behind the connection of every
    /// site: more or other parts do not help there, only closer sites, shorter connections or a thinner dielectric.
    /// An indication, not a proof: a resonance of a real part can dip below it in a narrow band.
    pub connection_limit_hz: Option<f64>,
}

struct Search<'a> {
    input: &'a DesignInput,
    freqs: Vec<f64>,
    base: Vec<PortMatrix>,
    /// Port index of every site.
    site_port: Vec<usize>,
    /// The search ends early once this says yes; its result is then thrown away.
    stop: &'a dyn Fn() -> bool,
}

type Choice = (usize, usize);

impl Search<'_> {
    fn state(&self, chosen: &[Choice]) -> Vec<PortMatrix> {
        let mut state = self.base.clone();
        for &c in chosen {
            self.connect(&mut state, c);
        }
        state
    }

    fn connect(&self, state: &mut [PortMatrix], (part, site): Choice) {
        let l = self.input.sites[site].mount_l_h;
        for (m, &f) in state.iter_mut().zip(&self.freqs) {
            m.connect(self.site_port[site], self.input.parts[part].impedance(f, l));
        }
    }

    fn excess(&self, ohms: f64) -> f64 {
        let e = (ohms / self.input.target_ohm).ln().max(0.0);
        e * e
    }

    fn penalty(&self, state: &[PortMatrix]) -> f64 {
        state.iter().map(|m| self.excess(m.seen().norm())).sum()
    }

    fn penalty_with(&self, state: &[PortMatrix], (part, site): Choice) -> f64 {
        let l = self.input.sites[site].mount_l_h;
        let p = &self.input.parts[part];
        let port = self.site_port[site];
        state
            .iter()
            .zip(&self.freqs)
            .map(|(m, &f)| self.excess(m.seen_with(port, p.impedance(f, l)).norm()))
            .sum()
    }

    /// (frequency, |Z| / target) of the largest |Z|.
    fn worst(&self, state: &[PortMatrix]) -> (f64, f64) {
        let mut w = (self.freqs[0], 0.0);
        for (m, &f) in state.iter().zip(&self.freqs) {
            let r = m.seen().norm() / self.input.target_ohm;
            if r > w.1 {
                w = (f, r);
            }
        }
        w
    }

    /// Adds capacitors to `chosen` until the grid meets the target or nothing helps.
    fn add(&self, chosen: &mut Vec<Choice>) {
        let mut state = self.state(chosen);
        let mut best = self.penalty(&state);
        let mut keep = chosen.len();
        while best > 0.0 && chosen.len() < self.input.max_added && chosen.len() < keep + PLATEAU {
            let mut pick: Option<(f64, Choice)> = None;
            for site in 0..self.input.sites.len() {
                if (self.stop)() {
                    return;
                }
                if chosen.iter().any(|c| c.1 == site) {
                    continue;
                }
                for part in 0..self.input.parts.len() {
                    let p = self.penalty_with(&state, (part, site));
                    if pick.is_none_or(|(b, _)| p < b) {
                        pick = Some((p, (part, site)));
                    }
                }
            }
            let Some((_, choice)) = pick else { break };
            self.connect(&mut state, choice);
            chosen.push(choice);
            let p = self.penalty(&state);
            if p < best {
                best = p;
                keep = chosen.len();
            }
        }
        chosen.truncate(keep);
    }

    /// Penalty of `state` without one of its capacitors: a branch of opposite sign in parallel cancels it.
    fn penalty_without(&self, state: &[PortMatrix], (part, site): Choice) -> f64 {
        let l = self.input.sites[site].mount_l_h;
        let p = &self.input.parts[part];
        let port = self.site_port[site];
        state
            .iter()
            .zip(&self.freqs)
            .map(|(m, &f)| self.excess(m.seen_with(port, -p.impedance(f, l)).norm()))
            .sum()
    }

    /// Takes out capacitors the penalty does not need, oldest first.
    fn prune(&self, chosen: &mut Vec<Choice>, removed: &mut Vec<Choice>) {
        let mut state = self.state(chosen);
        let limit = self.penalty(&state);
        let mut i = 0;
        while i < chosen.len() && !(self.stop)() {
            // cheap estimate first; only a promising removal is worth building the network again
            if self.penalty_without(&state, chosen[i]) <= limit + 1e-9 {
                let mut fewer = chosen.clone();
                let out = fewer.remove(i);
                let without = self.state(&fewer);
                if self.penalty(&without) <= limit {
                    *chosen = fewer;
                    state = without;
                    removed.push(out);
                    continue;
                }
            }
            i += 1;
        }
    }

    /// See [`Design::connection_limit_hz`].
    fn connection_limit(&self) -> Option<f64> {
        let ideal = Capacitor {
            name: String::new(),
            c_f: f64::INFINITY,
            esr_ohm: 1e-9 * self.input.target_ohm,
            esl_h: 0.0,
        };
        let mut limit = None;
        for (m, &f) in self.base.iter().zip(&self.freqs).rev() {
            let mut m = m.clone();
            for (site, &port) in self.input.sites.iter().zip(&self.site_port) {
                m.connect(port, ideal.impedance(f, site.mount_l_h));
            }
            if m.seen().norm() <= self.input.target_ohm {
                break;
            }
            limit = Some(f);
        }
        limit
    }

    fn steps(&self, chosen: &[Choice]) -> Vec<Step> {
        let mut state = self.base.clone();
        let mut before = self.worst(&state);
        let mut out = Vec::new();
        for &(part, site) in chosen {
            self.connect(&mut state, (part, site));
            let after = self.worst(&state);
            let (p, s) = (&self.input.parts[part], &self.input.sites[site]);
            out.push(Step {
                part,
                site,
                part_name: p.name.clone(),
                site_name: s.name.clone(),
                resonance_hz: p.resonance_hz(s.mount_l_h),
                worst_before: before,
                worst_after: after,
            });
            before = after;
        }
        out
    }
}

fn with_added(input: &DesignInput, chosen: &[Choice]) -> Pdn {
    let mut pdn = input.pdn.clone();
    pdn.capacitors
        .extend(chosen.iter().map(|&(part, site)| PlacedCapacitor {
            part: input.parts[part].clone(),
            port: input.sites[site].port,
            mount_l_h: input.sites[site].mount_l_h,
        }));
    pdn
}

/// Proposes decoupling capacitors that bring |Z| below the target. The result is a good solution, not a proven minimum.
/// The same input gives the same proposal.
pub fn design(input: &DesignInput) -> Result<Design, PdnAcError> {
    let done = design_unless(input, &|| false)?;
    Ok(done.expect("nothing stopped it"))
}

/// [`design`] that asks `stop` again and again and returns `None` once it says yes.
pub fn design_unless(
    input: &DesignInput,
    stop: &dyn Fn() -> bool,
) -> Result<Option<Design>, PdnAcError> {
    positive("target impedance", input.target_ohm)?;
    for (what, empty) in [
        ("part", input.parts.is_empty()),
        ("site", input.sites.is_empty()),
    ] {
        if empty {
            return Err(PdnAcError::NothingToChoose { what });
        }
    }
    if input.max_added > MAX_ADDED {
        return Err(PdnAcError::TooLarge {
            what: "capacitors to add",
            count: input.max_added,
            max: MAX_ADDED,
        });
    }
    for p in &input.parts {
        p.check()?;
    }
    for s in &input.sites {
        not_negative("mounting inductance", s.mount_l_h)?;
    }
    positive("points per decade", f64::from(input.range.per_decade))?;
    let range = SweepRange {
        per_decade: input.range.per_decade.max(MIN_PER_DECADE),
        ..input.range
    };
    let Some(before) = input.pdn.sweep_unless(range, stop)? else {
        return Ok(None);
    };
    let site_ports: Vec<Port> = input.sites.iter().map(|s| s.port).collect();
    let net = input.pdn.prepare(&site_ports)?;
    let sites: Vec<usize> = (0..input.sites.len()).map(|i| net.extra_port(i)).collect();
    // only the observation point and the sites are needed once the rail itself is connected
    let lumped = sites[0] == 0;
    let n = if lumped { 1 } else { 1 + sites.len() };
    let matrix = |f: f64| {
        let full = net.matrix(f);
        if lumped {
            return full;
        }
        let index = |i: usize| if i == 0 { 0 } else { sites[i - 1] };
        let z = (0..n)
            .flat_map(|i| (0..n).map(move |j| (i, j)))
            .map(|(i, j)| full.z[index(i) * full.n + index(j)])
            .collect();
        PortMatrix { n, z }
    };

    // the located resonances of the bare rail are part of the grid from the start
    let freqs: Vec<f64> = before.points.iter().map(|p| p.f_hz).collect();
    let entries = n * n * freqs.len();
    if entries > MAX_ENTRIES {
        return Err(PdnAcError::TooLarge {
            what: "sites and frequencies (matrix entries)",
            count: entries,
            max: MAX_ENTRIES,
        });
    }
    let mut base = Vec::with_capacity(freqs.len());
    for &f in &freqs {
        if stop() {
            return Ok(None);
        }
        base.push(matrix(f));
    }
    let mut search = Search {
        input,
        freqs,
        base,
        site_port: if lumped {
            vec![0; input.sites.len()]
        } else {
            (1..=input.sites.len()).collect()
        },
        stop,
    };

    let mut chosen: Vec<Choice> = Vec::new();
    let mut removed: Vec<Choice> = Vec::new();
    let mut after = before.clone();
    for _ in 0..ROUNDS {
        // a removal can free the place of a better part: repeat while the target is missed and something was removed
        for _ in 0..ROUNDS {
            search.add(&mut chosen);
            let count = chosen.len();
            search.prune(&mut chosen, &mut removed);
            if chosen.len() == count || search.penalty(&search.state(&chosen)) == 0.0 {
                break;
            }
        }
        // also ends a search that was told to stop
        let Some(swept) = with_added(input, &chosen).sweep_unless(range, stop)? else {
            return Ok(None);
        };
        after = swept;
        let missed: Vec<ZPoint> = after
            .points
            .iter()
            .filter(|p| p.extremum.is_some() && p.z.norm() > input.target_ohm)
            .copied()
            .collect();
        // the grid itself still misses the target: more points would not change that
        if missed.is_empty() || search.penalty(&search.state(&chosen)) > 0.0 {
            break;
        }
        for p in missed {
            let at = search.freqs.partition_point(|&f| f < p.f_hz);
            search.freqs.insert(at, p.f_hz);
            search.base.insert(at, matrix(p.f_hz));
        }
    }

    // a part taken out in one round and put back in a later one is not reported as removed
    removed.retain(|c| !chosen.contains(c));
    removed.sort_unstable();
    removed.dedup();
    let mut count_per_part = vec![0; input.parts.len()];
    for c in &chosen {
        count_per_part[c.0] += 1;
    }
    Ok(Some(Design {
        met: after.worst().z.norm() <= input.target_ohm,
        added: search.steps(&chosen),
        removed: removed
            .iter()
            .map(|&(part, site)| Removal {
                part_name: input.parts[part].name.clone(),
                site_name: input.sites[site].name.clone(),
            })
            .collect(),
        count_per_part,
        before,
        after,
        connection_limit_hz: search.connection_limit(),
    }))
}
