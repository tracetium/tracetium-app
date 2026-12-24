//! Random small circuits (2 to 8 nets) against an independent nodal analysis written in this file.
//!
//! Every net is a straight strip whose pads span its full width, so the copper between two neighbouring pads is
//! exactly the resistor `gap / (σ t w)` and the whole circuit is a lumped network. The oracle solves that network with
//! a dense Newton iteration over node voltages, branch currents and regulator input currents; it shares no code with
//! the solver. The rail rules (basis, references, verdict) are written down again from the contract.
//!
//! Not covered: barrels, pads on several layers, copper islands, a linear regulator given with `v_out < 0`, equal
//! supplies joined through series parts.

use std::collections::{BTreeMap, BTreeSet};

use tr_pdn::*;

const MM: f64 = 1e-3;
const T: f64 = 35e-6;
const SIGMA: f64 = 5.8e7;
const CASES: u64 = 600;

/// splitmix64: fixed seeds, no dependency.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
    fn chance(&mut self, p: f64) -> bool {
        self.range(0.0, 1.0) < p
    }
    fn range(&mut self, a: f64, b: f64) -> f64 {
        a + (b - a) * (self.next() >> 11) as f64 / (1u64 << 53) as f64
    }
    fn pick<T: Copy>(&mut self, v: &[T]) -> T {
        v[self.below(v.len())]
    }
    fn shuffle<T>(&mut self, v: &mut [T]) {
        for i in (1..v.len()).rev() {
            v.swap(i, self.below(i + 1));
        }
    }
}

/// Pads of a device terminal: (net, pads); several pads are one node.
type Term = (usize, Vec<usize>);

#[derive(Clone, Debug)]
enum Kind {
    /// `u(p) − u(n) = v − r·i`, `i` out of `p`.
    Source {
        v: f64,
        r: f64,
        p: Term,
        n: Term,
    },
    Sink {
        i: f64,
        p: Term,
        n: Term,
    },
    Resistor {
        r: f64,
        p: Term,
        n: Term,
    },
    /// `u(p) − u(n) = v + r·i`, `i` from `p` to `n`.
    Series {
        v: f64,
        r: f64,
        p: Term,
        n: Term,
    },
    Reg {
        v: f64,
        r: f64,
        input: RegulatorInput,
        ip: Term,
        inn: Term,
        p: Term,
        n: Term,
    },
}

/// A strip: width, and per pad in drawing order its left edge (pads are 1 mm long).
struct Strip {
    w: f64,
    x: Vec<f64>,
}

struct Circuit {
    nets: Vec<Strip>,
    devs: Vec<Kind>,
    limit: f64,
    j_limit: f64,
    rng: Rng,
}

impl Circuit {
    fn net(&mut self) -> usize {
        let w = self.rng.pick(&[1.0, 1.5, 2.0, 4.0]);
        self.nets.push(Strip { w, x: Vec::new() });
        self.nets.len() - 1
    }
    fn new_pad(&mut self, net: usize) -> usize {
        let gap = self.rng.pick(&[2.0, 5.0, 12.0]);
        let x = self.nets[net].x.last().map_or(0.0, |l| l + 1.0 + gap);
        self.nets[net].x.push(x);
        self.nets[net].x.len() - 1
    }
    fn own(&mut self, net: usize) -> Term {
        let p = self.new_pad(net);
        (net, vec![p])
    }
    /// A terminal that may share a pad with other devices (a common ground pin) or have two pins.
    fn shared(&mut self, net: usize) -> Term {
        let n = self.nets[net].x.len();
        if n > 0 && self.rng.chance(0.4) {
            return (net, vec![self.rng.below(n)]);
        }
        let mut pads = vec![self.new_pad(net)];
        if self.rng.chance(0.15) {
            pads.push(self.new_pad(net));
        }
        (net, pads)
    }
    fn r_out(&mut self) -> f64 {
        self.rng.pick(&[0.0, 0.0, 0.001, 0.02])
    }
    /// Output terminals and voltage of a supply `volts` (signed, against `gnd`), written either way round.
    fn output(&mut self, hot: usize, gnd: usize, volts: f64, flip: bool) -> (Term, Term, f64) {
        let (h, g) = (self.own(hot), self.shared(gnd));
        if flip {
            (g, h, -volts)
        } else {
            (h, g, volts)
        }
    }
    fn source(&mut self, hot: usize, gnd: usize, volts: f64, flip: bool) {
        let r = self.r_out();
        let (p, n, v) = self.output(hot, gnd, volts, flip);
        self.devs.push(Kind::Source { v, r, p, n });
    }
    fn load(&mut self, hot: usize, gnd: usize, volts: f64, max: f64) {
        let (h, g) = (self.shared(hot), self.shared(gnd));
        let (p, n) = if volts > 0.0 { (h, g) } else { (g, h) };
        if self.rng.chance(0.2) {
            let r = volts.abs() / self.rng.range(0.05, 1.0) / max;
            self.devs.push(Kind::Resistor { r, p, n });
        } else {
            let i = if self.rng.chance(0.15) {
                0.0
            } else {
                self.rng.range(0.01, max)
            };
            // a sink written the other way round with a negative current is the same load
            self.devs.push(if self.rng.chance(0.2) {
                Kind::Sink { i: -i, p: n, n: p }
            } else {
                Kind::Sink { i, p, n }
            });
        }
    }
    /// Series part from `up` to `down` (in the direction of the supply), written either way round.
    fn series(&mut self, up: usize, down: usize, sign: f64, drop: f64, r: f64) {
        let (a, b) = (self.own(up), self.own(down));
        // the magnitude falls by `drop`: u(up) − u(down) = sign · drop
        let v = sign * drop;
        self.devs.push(if self.rng.chance(0.5) {
            Kind::Series { v, r, p: a, n: b }
        } else {
            Kind::Series {
                v: -v,
                r,
                p: b,
                n: a,
            }
        });
    }
    fn generate(seed: u64) -> Self {
        let mut rng = Rng(seed);
        let limit = rng.pick(&[0.005, 0.01, 0.02, 0.05]);
        let j_limit = rng.pick(&[5e6, 2e7, 1e8]);
        let mut c = Self {
            nets: vec![],
            devs: vec![],
            limit,
            j_limit,
            rng,
        };
        let budget = 2 + c.rng.below(7);
        let gnd = c.net();
        let mut grounds = vec![gnd];
        // (net, volts): supplies further stages can draw from
        let mut rails: Vec<(usize, f64)> = Vec::new();
        for k in 0..1 + c.rng.below(2) {
            if k > 0 && c.nets.len() >= budget {
                break;
            }
            let v = c.rng.pick(&[5.0, 12.0, 24.0, -5.0, -12.0]);
            let hot = c.net();
            let flip = c.rng.chance(0.4);
            c.source(hot, gnd, v, flip);
            if c.rng.chance(0.25) {
                c.source(hot, gnd, v, flip);
            }
            rails.push((hot, v));
        }
        while c.nets.len() < budget {
            match c.rng.below(18) {
                0 if grounds.len() < 2 => {
                    let ag = c.net();
                    let r = c.rng.pick(&[0.0, 0.005]);
                    c.series(gnd, ag, 1.0, 0.0, r);
                    grounds.push(ag);
                }
                1 | 2 => {
                    let (up, v) = c.rng.pick(&rails);
                    let down = c.net();
                    let drop = if v.abs() > 2.0 {
                        c.rng.pick(&[0.0, 0.0, 0.3, 0.7])
                    } else {
                        0.0
                    };
                    let r = c.rng.pick(&[0.0, 0.02]);
                    c.series(up, down, v.signum(), drop, r);
                    rails.push((down, v.signum() * (v.abs() - drop)));
                }
                3 => {
                    // a net behind a resistor: no rail
                    let (up, v) = c.rng.pick(&rails);
                    let down = c.net();
                    let (p, n) = (c.own(up), c.own(down));
                    c.devs.push(Kind::Resistor { r: 10.0, p, n });
                    // into the ground of its own circuit (an isolated rail has its own)
                    let g = c.ground_of(up, &grounds);
                    c.load(down, g, v, 0.05);
                }
                4 | 5 if c.nets.len() + 4 <= budget => {
                    // two supplies joined through series parts, the lower one behind one part more
                    let sign = c.rng.pick(&[1.0, -1.0]);
                    let (hi, lo, f, x) = (c.net(), c.net(), c.net(), c.net());
                    c.source(hi, gnd, sign * 5.0, false);
                    let low = c.rng.pick(&[3.3, 4.5]);
                    c.source(lo, gnd, sign * low, false);
                    c.series(hi, x, sign, 0.0, 2.0);
                    c.series(lo, f, sign, 0.0, 0.02);
                    c.series(f, x, sign, 0.0, 2.0);
                    c.load(x, gnd, sign * low, 0.2);
                }
                10 if c.nets.len() + 3 <= budget => {
                    // one net fed by +5 V from gnd and −5 V from a net 5 V above it, a part with a fixed drop of
                    // either sign behind it, loads into x from both sides
                    let (hot, top, x) = (c.net(), c.net(), c.net());
                    let f0 = c.rng.chance(0.4);
                    c.source(hot, gnd, 5.0, f0);
                    let flip = c.rng.chance(0.4);
                    c.source(hot, top, -5.0, flip);
                    let drop = c.rng.pick(&[0.3, -0.3, 0.0]);
                    let r = c.rng.pick(&[0.0, 0.02]);
                    c.series(hot, x, 1.0, drop, r);
                    c.load(x, top, -(5.0 + drop), 0.5);
                    c.load(x, gnd, 5.0 - drop, 0.5);
                }
                11 if grounds.len() == 2 => {
                    // a linear regulator on the ground behind the part, loads back into both grounds
                    let ag = grounds[1];
                    c.regulator_on(&mut rails, Some(ag));
                    let (out, v) = *rails.last().expect("pushed");
                    c.load(out, gnd, v, 0.5);
                }
                12 if grounds.len() < 2 => {
                    // a ground reached through two parts side by side with different fixed drops
                    let ag = c.net();
                    let d = c.rng.pick(&[0.0, 0.3]);
                    c.series(gnd, ag, 1.0, d, 0.05);
                    let d = c.rng.pick(&[0.0, 0.31]);
                    c.series(gnd, ag, 1.0, d, 0.05);
                    grounds.push(ag);
                }
                13 if grounds.len() == 2 && c.nets.len() + 2 <= budget => {
                    // a power ground behind the ground behind the part, a regulator on the middle one, a load from a
                    // supply of the common ground into the power ground: its current passes the middle ground
                    let (ag, pg) = (grounds[1], c.net());
                    let r = c.rng.pick(&[0.0, 0.001]);
                    c.series(ag, pg, 1.0, 0.0, r);
                    if c.rng.chance(0.5) {
                        // and a direct path beside it, shorter in parts though the current takes both
                        c.series(gnd, pg, 1.0, 0.0, 0.5);
                    }
                    c.regulator_on(&mut rails, Some(ag));
                    // the regulator's load returns into the power ground: round a ring of grounds, its current
                    // hardly passes the common ground
                    let (out, vo) = *rails.last().expect("pushed");
                    c.load(out, pg, vo, 0.05);
                    let comp = c.circuits();
                    let own: Vec<_> = rails
                        .iter()
                        .copied()
                        .filter(|q| comp[q.0] == comp[gnd])
                        .collect();
                    let (hot, v) = c.rng.pick(&own);
                    c.load(hot, pg, v, 2.0);
                }
                14 if c.nets.len() + 3 <= budget => {
                    // a supply through two parts in a row, a floating supply standing on the net between them, the
                    // load only behind the second part
                    let (up, v) = c.rng.pick(&rails);
                    let (mid, down, vf) = (c.net(), c.net(), c.net());
                    let r = c.rng.pick(&[0.02, 0.5]);
                    c.series(up, mid, v.signum(), 0.0, r);
                    let drop = if v.abs() > 2.0 {
                        c.rng.pick(&[0.0, 0.3])
                    } else {
                        0.0
                    };
                    c.series(mid, down, v.signum(), drop, 0.001);
                    let flip = c.rng.chance(0.4);
                    c.source(vf, mid, 12.0, flip);
                    c.load(vf, mid, 12.0, 0.05);
                    let g = c.ground_of(up, &grounds);
                    c.load(down, g, v.signum() * (v.abs() - drop), 1.0);
                }
                15 if c.nets.len() + 2 <= budget => {
                    // a virtual ground: two parts from a supply to the ground, a floating supply on the net between,
                    // loads across each part
                    let strong: Vec<_> =
                        rails.iter().copied().filter(|q| q.1.abs() >= 4.0).collect();
                    let (up, v) = c.rng.pick(&strong);
                    let g = c.ground_of(up, &grounds);
                    let (mid, vf) = (c.net(), c.net());
                    c.series(up, mid, v.signum(), 0.0, 10.0);
                    c.series(mid, g, v.signum(), 0.0, 10.0);
                    let flip = c.rng.chance(0.4);
                    c.source(vf, mid, 3.3, flip);
                    c.load(vf, mid, 3.3, 0.05);
                    c.load(up, mid, v, 0.02);
                    c.load(mid, g, v, 0.02);
                }
                16 if c.nets.len() + 4 <= budget => {
                    // a load between two nets behind parts from a supply and from its ground, a floating supply
                    // standing on each of them
                    let strong: Vec<_> =
                        rails.iter().copied().filter(|q| q.1.abs() >= 4.0).collect();
                    let (up, v) = c.rng.pick(&strong);
                    let g = c.ground_of(up, &grounds);
                    let (mp, mg, fp, fg) = (c.net(), c.net(), c.net(), c.net());
                    let r = c.rng.pick(&[0.02, 0.1]);
                    c.series(up, mp, v.signum(), 0.0, r);
                    c.series(mg, g, v.signum(), 0.0, r);
                    for (f, on) in [(fp, mp), (fg, mg)] {
                        let flip = c.rng.chance(0.4);
                        c.source(f, on, 1.2, flip);
                        c.load(f, on, 1.2, 0.02);
                    }
                    c.load(mp, mg, v, 1.0);
                }
                17 if c.nets.len() + 2 <= budget => {
                    // parts side by side with different drops, then one more part with a drop that shifts every
                    // path's nominal, so the one that ends nearest 0 need not be an extreme on the way
                    let strong: Vec<_> =
                        rails.iter().copied().filter(|q| q.1.abs() >= 4.0).collect();
                    let (up, v) = c.rng.pick(&strong);
                    let g = c.ground_of(up, &grounds);
                    let (mid, end) = (c.net(), c.net());
                    let side = 2 + c.rng.below(3);
                    for k in 0..side {
                        let drop = c.rng.pick(&[0.0, 0.5, 1.0, 1.5]) + 0.01 * k as f64;
                        let r = c.rng.pick(&[1.0, 100.0]);
                        c.series(up, mid, v.signum(), drop, r);
                    }
                    let tail = v.abs() - c.rng.pick(&[0.6, 1.1, 2.0]);
                    c.series(mid, end, v.signum(), tail, 1.0);
                    c.load(end, g, v.signum() * 0.5, 0.05);
                }
                _ => c.regulator(&mut rails, &mut grounds, budget),
            }
        }
        for (hot, v) in rails {
            for _ in 0..1 + c.rng.below(2) {
                // an isolated rail returns to its own ground, kept as the partner of the regulator output
                let g = c.ground_of(hot, &grounds);
                c.load(hot, g, v, 2.0);
            }
        }
        for n in 0..c.nets.len() {
            if c.nets[n].x.is_empty() {
                c.new_pad(n);
            }
        }
        let mut devs = std::mem::take(&mut c.devs);
        c.rng.shuffle(&mut devs);
        c.devs = devs;
        c
    }
    fn regulator(&mut self, rails: &mut Vec<(usize, f64)>, grounds: &mut [usize], budget: usize) {
        let isolated = self.nets.len() + 1 < budget && self.rng.chance(0.2 * 0.6);
        self.regulator_with(rails, grounds, None, isolated);
    }
    /// A linear regulator with both grounds on `on`.
    fn regulator_on(&mut self, rails: &mut Vec<(usize, f64)>, on: Option<usize>) {
        self.regulator_with(rails, &[], on, false);
    }
    fn regulator_with(
        &mut self,
        rails: &mut Vec<(usize, f64)>,
        grounds: &[usize],
        on: Option<usize>,
        isolated: bool,
    ) {
        // from a stiff enough rail of the same circuit: a constant-power load on a weak one has no solution
        let comp = self.circuits();
        let strong: Vec<_> = rails
            .iter()
            .copied()
            .filter(|r| r.1.abs() >= 4.0 && on.is_none_or(|g| comp[g] == comp[r.0]))
            .collect();
        let (up, vin) = self.rng.pick(&strong);
        let gi = match on {
            Some(g) => g,
            None => self.ground_of(up, grounds),
        };
        let out = self.net();
        let linear = on.is_some() || (!isolated && self.rng.chance(0.4));
        let go = if isolated {
            self.net()
        } else {
            match on {
                Some(g) => g,
                None => self.ground_of(up, grounds),
            }
        };
        let mag = self.rng.pick(&[1.0, 1.8, 3.3]);
        let sign = if linear || self.rng.chance(0.6) {
            vin.signum()
        } else {
            -vin.signum()
        };
        // a linear regulator is written so that its output voltage and current are positive
        let flip = if linear {
            sign < 0.0
        } else {
            self.rng.chance(0.4)
        };
        let r = self.r_out();
        // the ground side of input and output is often one pin of the part
        let (h, g) = (self.shared(up), self.shared(gi));
        let (mut p, mut n, v) = self.output(out, go, sign * mag, flip);
        if go == gi && self.rng.chance(0.5) {
            *(if flip { &mut p } else { &mut n }) = g.clone();
        }
        let (ip, inn) = if vin > 0.0 { (h, g) } else { (g, h) };
        let input = if linear {
            RegulatorInput::Bias(self.rng.pick(&[0.0, 0.005, 0.1]))
        } else {
            RegulatorInput::Efficiency(self.rng.pick(&[0.8, 0.9, 1.0]))
        };
        self.devs.push(Kind::Reg {
            v,
            r,
            input,
            ip,
            inn,
            p,
            n,
        });
        rails.push((out, sign * mag));
    }
    /// A ground of the circuit `hot` belongs to: its isolated ground, or one of the common grounds.
    fn ground_of(&mut self, hot: usize, grounds: &[usize]) -> usize {
        let comp = self.circuits();
        let own: Vec<usize> = grounds
            .iter()
            .copied()
            .filter(|&g| comp[g] == comp[hot])
            .collect();
        if !own.is_empty() {
            return self.rng.pick(&own);
        }
        // isolated: follow the series parts back to the regulator output and take its other side
        let mut at = BTreeSet::from([hot]);
        loop {
            for d in &self.devs {
                if let Kind::Reg { p, n, .. } = d {
                    if at.contains(&p.0) {
                        return n.0;
                    }
                    if at.contains(&n.0) {
                        return p.0;
                    }
                }
            }
            for d in &self.devs {
                if let Kind::Series { p, n, .. } = d {
                    if at.contains(&p.0) || at.contains(&n.0) {
                        at.extend([p.0, n.0]);
                    }
                }
            }
        }
    }
    /// Circuit number of every net: joined by resistors, series parts, sources and regulator outputs.
    fn circuits(&self) -> Vec<usize> {
        let mut c: Vec<usize> = (0..self.nets.len()).collect();
        for d in &self.devs {
            if let Kind::Source { p, n, .. }
            | Kind::Resistor { p, n, .. }
            | Kind::Series { p, n, .. }
            | Kind::Reg { p, n, .. } = d
            {
                let (a, b) = (c[p.0], c[n.0]);
                c.iter_mut().filter(|x| **x == b).for_each(|x| *x = a);
            }
        }
        c
    }

    fn problem(&mut self) -> DcProblem {
        let y = |w: f64| w * MM;
        let mut nets: Vec<NetCopper> = Vec::new();
        for (k, s) in self.nets.iter().enumerate() {
            let len = s.x.last().copied().unwrap_or(0.0) + 1.0;
            let mut terminals: Vec<Terminal> =
                s.x.iter()
                    .enumerate()
                    .map(|(i, x)| Terminal {
                        soldered: None,
                        pad_id: format!("n{k}p{i}"),
                        pin: pin(k, i),
                        contacts: vec![LayerContact {
                            layer: LayerIndex(0),
                            poly: Poly::rect(
                                Point::new(x * MM, 0.0),
                                Point::new((x + 1.0) * MM, y(s.w)),
                            ),
                        }],
                    })
                    .collect();
            self.rng.shuffle(&mut terminals);
            nets.push(NetCopper {
                net: key(k),
                areas: vec![LayerCopper {
                    layer: LayerIndex(0),
                    polys: vec![Poly::rect(
                        Point::new(0.0, 0.0),
                        Point::new(len * MM, y(s.w)),
                    )],
                }],
                barrels: vec![],
                terminals,
            });
        }
        self.rng.shuffle(&mut nets);
        let t = |t: &Term| DeviceTerminal {
            net: key(t.0),
            pins: t.1.iter().map(|&i| pin(t.0, i)).collect(),
        };
        let devices = self
            .devs
            .iter()
            .enumerate()
            .map(|(d, k)| Device {
                id: DeviceId(format!("d{d}")),
                kind: match k {
                    Kind::Source { v, r, p, n } => DeviceKind::VoltageSource {
                        v: *v,
                        r_out: *r,
                        pos: t(p),
                        neg: t(n),
                    },
                    Kind::Sink { i, p, n } => DeviceKind::CurrentSink {
                        i: *i,
                        pos: t(p),
                        neg: t(n),
                    },
                    Kind::Resistor { r, p, n } => DeviceKind::Resistor {
                        r: *r,
                        a: t(p),
                        b: t(n),
                    },
                    Kind::Series { v, r, p, n } => DeviceKind::Series {
                        r: *r,
                        v_drop: *v,
                        a: t(p),
                        b: t(n),
                    },
                    Kind::Reg {
                        v,
                        r,
                        input,
                        ip,
                        inn,
                        p,
                        n,
                    } => DeviceKind::Regulator {
                        v_out: *v,
                        r_out: *r,
                        input: *input,
                        in_pos: t(ip),
                        in_neg: t(inn),
                        out_pos: t(p),
                        out_neg: t(n),
                    },
                },
            })
            .collect();
        DcProblem {
            layers: vec![CopperLayer {
                index: LayerIndex(0),
                thickness_m: T,
                z_m: 0.0,
            }],
            nets,
            devices,
            material: Material::annealed_copper(20.0),
            mesh: MeshSettings {
                max_edge_m: 2.0 * MM,
                min_edge_m: 0.2 * MM,
            },
            limits: Limits {
                max_drop_fraction: Some(self.limit),
                max_current_density: Some(self.j_limit),
                max_barrel_current: None,
            },
        }
    }
}

fn key(k: usize) -> NetKey {
    NetKey(format!("n{k}"))
}

fn pin(net: usize, pad: usize) -> PinRef {
    PinRef::new(format!("N{net}"), pad.to_string())
}

/// Dense Gaussian elimination with partial pivoting.
fn gauss(mut a: Vec<Vec<f64>>, mut b: Vec<f64>) -> Vec<f64> {
    let n = b.len();
    for c in 0..n {
        let p = (c..n)
            .max_by(|&i, &j| a[i][c].abs().total_cmp(&a[j][c].abs()))
            .unwrap();
        assert!(a[p][c].abs() > 1e-12, "the generated circuit is singular");
        a.swap(c, p);
        b.swap(c, p);
        let pivot = a[c].clone();
        for r in c + 1..n {
            let f = a[r][c] / pivot[c];
            if f != 0.0 {
                a[r].iter_mut()
                    .zip(&pivot)
                    .skip(c)
                    .for_each(|(x, y)| *x -= f * y);
                b[r] -= f * b[c];
            }
        }
    }
    for c in (0..n).rev() {
        b[c] = (b[c] - (c + 1..n).map(|k| a[c][k] * b[k]).sum::<f64>()) / a[c][c];
    }
    b
}

/// The oracle's solution: pad voltages (in the contract's zero) and pad currents per net.
struct Truth {
    u: Vec<Vec<f64>>,
    i: Vec<Vec<f64>>,
    /// largest |J| and copper loss per net
    j: Vec<f64>,
    power: Vec<f64>,
}

/// Nodal analysis: node voltages, a current per voltage-defined branch, an input current per regulator.
fn nodal(c: &Circuit) -> Truth {
    let mut first = Vec::new();
    let mut n = 0;
    for s in &c.nets {
        first.push(n);
        n += s.x.len();
    }
    // pads of one terminal are one node
    let mut node: Vec<usize> = (0..n).collect();
    for d in &c.devs {
        let terms = match d {
            Kind::Reg { ip, inn, p, n, .. } => vec![ip, inn, p, n],
            Kind::Source { p, n, .. }
            | Kind::Sink { p, n, .. }
            | Kind::Resistor { p, n, .. }
            | Kind::Series { p, n, .. } => vec![p, n],
        };
        for (net, pads) in terms {
            for w in pads.windows(2) {
                let (a, b) = (node[first[*net] + w[0]], node[first[*net] + w[1]]);
                node.iter_mut().filter(|x| **x == b).for_each(|x| *x = a);
            }
        }
    }
    let at = |t: &Term| node[first[t.0] + t.1[0]];
    let mut size = n;
    let mut branch = vec![0; c.devs.len()];
    let mut input = vec![0; c.devs.len()];
    for (d, k) in c.devs.iter().enumerate() {
        if matches!(
            k,
            Kind::Source { .. } | Kind::Series { .. } | Kind::Reg { .. }
        ) {
            branch[d] = size;
            size += 1;
        }
        if matches!(k, Kind::Reg { .. }) {
            input[d] = size;
            size += 1;
        }
    }
    let g = |s: &Strip, k: usize| SIGMA * T * s.w / (s.x[k + 1] - s.x[k] - 1.0);
    // one grounded node per circuit replaces its Kirchhoff equation (the sum of the others)
    let comp = c.circuits();
    let mut pinned = BTreeMap::new();
    for net in 0..c.nets.len() {
        pinned.entry(comp[net]).or_insert(node[first[net]]);
    }
    let pinned: BTreeSet<usize> = pinned.into_values().collect();
    let mut x = vec![0.0; size];
    for step in 0..60 {
        // residual f(x) and Jacobian; rows of nodes: current flowing out into the copper and devices
        let mut a = vec![vec![0.0; size]; size];
        let mut f = vec![0.0; size];
        let cond = |p: usize, q: usize, g: f64, a: &mut Vec<Vec<f64>>, f: &mut Vec<f64>| {
            for (s, o) in [(p, q), (q, p)] {
                a[s][s] += g;
                a[s][o] -= g;
                f[s] += g * (x[s] - x[o]);
            }
        };
        for (net, s) in c.nets.iter().enumerate() {
            for k in 0..s.x.len() - 1 {
                let (p, q) = (node[first[net] + k], node[first[net] + k + 1]);
                if p != q {
                    cond(p, q, g(s, k), &mut a, &mut f);
                }
            }
        }
        // current x[k]·s leaves node p and enters q
        let flow = |p: usize, q: usize, k: usize, a: &mut Vec<Vec<f64>>, f: &mut Vec<f64>| {
            a[p][k] += 1.0;
            a[q][k] -= 1.0;
            f[p] += x[k];
            f[q] -= x[k];
        };
        for (d, k) in c.devs.iter().enumerate() {
            let b = branch[d];
            match k {
                Kind::Sink { i, p, n } => {
                    f[at(p)] += i;
                    f[at(n)] -= i;
                }
                Kind::Resistor { r, p, n } => cond(at(p), at(n), 1.0 / r, &mut a, &mut f),
                Kind::Series { v, r, p, n } => {
                    let (p, n) = (at(p), at(n));
                    flow(p, n, b, &mut a, &mut f);
                    a[b][p] += 1.0;
                    a[b][n] -= 1.0;
                    a[b][b] -= r;
                    f[b] = x[p] - x[n] - v - r * x[b];
                }
                Kind::Source { v, r, p, n } | Kind::Reg { v, r, p, n, .. } => {
                    let (p, n) = (at(p), at(n));
                    flow(n, p, b, &mut a, &mut f);
                    a[b][p] += 1.0;
                    a[b][n] -= 1.0;
                    a[b][b] += r;
                    f[b] = x[p] - x[n] - v + r * x[b];
                }
            }
            if let Kind::Reg {
                input: law,
                ip,
                inn,
                p,
                n,
                ..
            } = k
            {
                let (ip, inn, p, n, i) = (at(ip), at(inn), at(p), at(n), input[d]);
                flow(ip, inn, i, &mut a, &mut f);
                match law {
                    RegulatorInput::Bias(iq) => {
                        a[i][i] = 1.0;
                        a[i][b] = -1.0;
                        f[i] = x[i] - x[b] - iq;
                    }
                    RegulatorInput::Efficiency(_) if step == 0 => {
                        // start: no input current
                        a[i][i] = 1.0;
                    }
                    RegulatorInput::Efficiency(e) => {
                        // e · v_in · i_in = v_out · i_out
                        let (vi, vo) = (x[ip] - x[inn], x[p] - x[n]);
                        a[i][ip] += e * x[i];
                        a[i][inn] -= e * x[i];
                        a[i][i] += e * vi;
                        a[i][p] -= x[b];
                        a[i][n] += x[b];
                        a[i][b] -= vo;
                        f[i] = e * vi * x[i] - vo * x[b];
                    }
                }
            }
        }
        for k in 0..n {
            if node[k] != k || pinned.contains(&k) {
                a[k] = vec![0.0; size];
                a[k][k] = 1.0;
                f[k] = 0.0;
            }
        }
        let dx = gauss(a, f);
        let change = dx.iter().fold(0.0f64, |m, v| m.max(v.abs()));
        x.iter_mut().zip(&dx).for_each(|(x, d)| *x -= d);
        let size = x.iter().fold(1.0f64, |m, v| m.max(v.abs()));
        if step > 1 && change < 1e-10 * size {
            break;
        }
        assert!(
            step < 59,
            "the oracle's Newton iteration does not converge: {change:e} {:?}",
            c.devs
        );
    }
    // zero of each circuit: return terminal of the first source or regulator output in device order
    let mut zero = BTreeMap::new();
    for k in &c.devs {
        if let Kind::Source { n, .. } | Kind::Reg { n, .. } = k {
            zero.entry(comp[n.0]).or_insert(x[at(n)]);
        }
    }
    let mut t = Truth {
        u: vec![],
        i: vec![],
        j: vec![],
        power: vec![],
    };
    for (net, s) in c.nets.iter().enumerate() {
        let u: Vec<f64> = (0..s.x.len())
            .map(|k| x[node[first[net] + k]] - zero[&comp[net]])
            .collect();
        let mut i = vec![0.0; u.len()];
        let (mut j, mut power) = (0.0f64, 0.0);
        for k in 0..u.len() - 1 {
            let cur = g(s, k) * (u[k] - u[k + 1]);
            i[k] -= cur;
            i[k + 1] += cur;
            j = j.max(cur.abs() / (s.w * MM * T));
            power += cur * (u[k] - u[k + 1]);
        }
        t.u.push(u);
        t.i.push(i);
        t.j.push(j);
        t.power.push(power);
    }
    t
}

/// One way a net is judged: against `basis`, as the output (`supply`) or the return of the referenced devices.
#[derive(Clone, Debug)]
struct Role {
    supply: bool,
    basis: f64,
    /// return terminal's voltage, expected voltage above it, sign of the feeding voltage
    refs: Vec<(f64, f64, f64)>,
}

impl Role {
    fn drop(&self, u: &[f64]) -> f64 {
        let mut worst = 0.0f64;
        for &(zero, target, sign) in &self.refs {
            for x in u {
                let short = target - (x - zero);
                worst = worst.max(if self.supply {
                    sign * short
                } else {
                    short.abs()
                });
            }
        }
        worst
    }
}

/// Every simple path from `start` along `edges` (a, b, v with u(b) = u(a) − v, walked either way) through nets that
/// `enter` allows, as (net, sum of the rises on the way) at the end of each path of the fewest parts to that net.
fn shortest_paths(
    edges: &[(usize, usize, f64)],
    n: usize,
    start: usize,
    enter: &dyn Fn(usize) -> bool,
) -> Vec<Vec<f64>> {
    // all simple paths by brute force, then per net those of the fewest parts
    fn walk(
        at: usize,
        rise: f64,
        len: usize,
        on: &mut Vec<bool>,
        edges: &[(usize, usize, f64)],
        enter: &dyn Fn(usize) -> bool,
        out: &mut Vec<Vec<(usize, f64)>>,
    ) {
        out[at].push((len, rise));
        for &(a, b, v) in edges {
            for (from, to, r) in [(a, b, -v), (b, a, v)] {
                if from == at && !on[to] && enter(to) {
                    on[to] = true;
                    walk(to, rise + r, len + 1, on, edges, enter, out);
                    on[to] = false;
                }
            }
        }
    }
    let mut all: Vec<Vec<(usize, f64)>> = vec![Vec::new(); n];
    let mut on = vec![false; n];
    on[start] = true;
    walk(start, 0.0, 0, &mut on, edges, enter, &mut all);
    all.into_iter()
        .map(|p| {
            let best = p.iter().map(|x| x.0).min();
            p.iter()
                .filter(|x| Some(x.0) == best)
                .map(|x| x.1)
                .collect()
        })
        .collect()
}

/// The fewest parts on a simple path from `start` to each net through nets that `enter` allows, by brute force.
fn fewest_parts(
    edges: &[(usize, usize, f64)],
    n: usize,
    start: usize,
    enter: &dyn Fn(usize) -> bool,
) -> Vec<Option<usize>> {
    fn walk(
        at: usize,
        len: usize,
        on: &mut Vec<bool>,
        edges: &[(usize, usize, f64)],
        enter: &dyn Fn(usize) -> bool,
        best: &mut Vec<Option<usize>>,
    ) {
        if best[at].is_some_and(|b| b <= len) && len > 0 {
            return;
        }
        best[at] = Some(best[at].map_or(len, |b| b.min(len)));
        for &(a, b, _) in edges {
            for (from, to) in [(a, b), (b, a)] {
                if from == at && !on[to] && enter(to) {
                    on[to] = true;
                    walk(to, len + 1, on, edges, enter, best);
                    on[to] = false;
                }
            }
        }
    }
    let mut best = vec![None; n];
    let mut on = vec![false; n];
    on[start] = true;
    walk(start, 0, &mut on, edges, enter, &mut best);
    best
}

/// Every net on any simple path from `start` to a net of `targets`, by brute force over all simple paths through nets
/// that `enter` allows, that carries at least 1 % of 1 A sent from the target to `start` through those nets' parts
/// alone (each net one node, an ideal part 1 nΩ).
fn on_simple_paths(
    edges: &[(usize, usize, f64)],
    edge_r: &[f64],
    n: usize,
    start: usize,
    targets: &[bool],
    enter: &dyn Fn(usize) -> bool,
) -> Vec<bool> {
    fn walk(
        path: &mut Vec<usize>,
        edges: &[(usize, usize, f64)],
        enter: &dyn Fn(usize) -> bool,
        out: &mut Vec<Vec<usize>>,
    ) {
        out.push(path.clone());
        let at = *path.last().expect("start");
        for &(a, b, _) in edges {
            for (from, to) in [(a, b), (b, a)] {
                if from == at && !path.contains(&to) && enter(to) {
                    path.push(to);
                    walk(path, edges, enter, out);
                    path.pop();
                }
            }
        }
    }
    let mut paths = Vec::new();
    walk(&mut vec![start], edges, enter, &mut paths);
    let mut on = vec![false; n];
    for t in (0..n).filter(|&t| targets[t]) {
        let mut way = vec![false; n];
        for p in paths.iter().filter(|p| p.last() == Some(&t)) {
            for &k in p {
                way[k] = true;
            }
        }
        if !way[t] {
            continue;
        }
        // nodal analysis of the parts among those nets, `start` at 0 V, 1 A into `t`
        let idx: Vec<usize> = (0..n).filter(|&k| way[k]).collect();
        let at = |k: usize| idx.iter().position(|&x| x == k);
        let m = idx.len();
        let mut a = vec![vec![0.0; m]; m];
        let part = |e: usize| -> Option<(usize, usize, f64)> {
            let (x, y, _) = edges[e];
            let (i, j) = (at(x)?, at(y)?);
            (i != j).then(|| (i, j, 1.0 / edge_r[e].max(1e-9)))
        };
        for e in 0..edges.len() {
            if let Some((i, j, g)) = part(e) {
                a[i][i] += g;
                a[j][j] += g;
                a[i][j] -= g;
                a[j][i] -= g;
            }
        }
        let s0 = at(start).expect("start");
        for (i, row) in a.iter_mut().enumerate() {
            if i == s0 {
                row.iter_mut().for_each(|x| *x = 0.0);
                row[s0] = 1.0;
            } else {
                row[s0] = 0.0;
            }
        }
        let mut b = vec![0.0; m];
        let ti = at(t).expect("target");
        if ti != s0 {
            b[ti] = 1.0;
        }
        let u = gauss(a, b);
        let mut through = vec![0.0; m];
        for e in 0..edges.len() {
            if let Some((i, j, g)) = part(e) {
                let f = (g * (u[i] - u[j])).abs() / 2.0;
                through[i] += f;
                through[j] += f;
            }
        }
        for (i, &k) in idx.iter().enumerate() {
            if i == s0 || i == ti || through[i] >= 0.01 {
                on[k] = true;
            }
        }
    }
    on
}

/// Roles of every net by the contract, in one rule: each source or regulator output gives its output role along the
/// paths of fewest series parts to every net with no source or regulator on it, and to a net with one only on the way
/// of this supply's current: a return on any simple path of parts from its return net to a net where a load,
/// resistor or regulator input of it ends, an output on any from its output net (never into or
/// through another output) to a net where a consumer of it starts. A consumer of a supply has one end reached from its
/// output and the other from its return through parts (whatever the roles on the way), turned from the output side. Per net an output keeps the lowest |nominal|, a return every reference,
/// each against its own device's voltage.
fn roles(c: &Circuit, t: &Truth) -> Vec<Vec<Role>> {
    let n = c.nets.len();
    let mut edges: Vec<(usize, usize, f64)> = Vec::new();
    // resistance of each edge (0 for a net tie)
    let mut edge_r: Vec<f64> = Vec::new();
    // (output net, return net, voltage, voltage delivered at the output pin above the return pin, return pin's voltage)
    let mut feeds: Vec<(usize, usize, f64, f64, f64)> = Vec::new();
    let mut consumers: Vec<(usize, usize)> = Vec::new();
    for d in &c.devs {
        match d {
            Kind::Source { v, p, n, .. } | Kind::Reg { v, p, n, .. } => {
                if v.abs() < 1e-3 {
                    edges.push((p.0, n.0, *v));
                    edge_r.push(0.0);
                } else {
                    let zero = t.u[n.0][n.1[0]];
                    feeds.push((p.0, n.0, *v, t.u[p.0][p.1[0]] - zero, zero));
                }
            }
            Kind::Series { v, r, p, n } => {
                edges.push((p.0, n.0, *v));
                edge_r.push(*r);
            }
            Kind::Sink { .. } | Kind::Resistor { .. } => {}
        }
        match d {
            Kind::Sink { p, n, .. }
            | Kind::Resistor { p, n, .. }
            | Kind::Reg { ip: p, inn: n, .. } => {
                consumers.push((p.0, n.0));
                consumers.push((n.0, p.0));
            }
            _ => {}
        }
    }
    let mut own_output = vec![false; n];
    let mut own_role = vec![false; n];
    for f in &feeds {
        own_output[f.0] = true;
        own_role[f.0] = true;
        own_role[f.1] = true;
    }
    // per net: outputs as (|nominal|, reference), returns likewise
    type Found = Vec<Vec<(f64, (f64, f64, f64))>>;
    let mut outs: Found = vec![Vec::new(); n];
    let mut rets: Found = vec![Vec::new(); n];
    for &(hi, lo, v, delivered, zero) in &feeds {
        // its consumers: one end reached from the output, the other from the return, whatever the roles on the way,
        // turned from the output side (fewer parts from the output) to the return side
        let d_out = fewest_parts(&edges, n, hi, &|k| !own_output[k]);
        let d_ret = fewest_parts(&edges, n, lo, &|_| true);
        let far = |d: Option<usize>| d.unwrap_or(usize::MAX / 4);
        let (mut ends_out, mut ends_ret) = (vec![false; n], vec![false; n]);
        for &(x, y) in &consumers {
            if d_out[x].is_some()
                && d_ret[y].is_some()
                && far(d_out[x]) + far(d_ret[y]) < far(d_out[y]) + far(d_ret[x])
            {
                ends_out[x] = true;
                ends_ret[y] = true;
            }
        }
        let way_out = on_simple_paths(&edges, &edge_r, n, hi, &ends_out, &|k| !own_output[k]);
        let way_ret = on_simple_paths(&edges, &edge_r, n, lo, &ends_ret, &|_| true);
        let out_reach = shortest_paths(&edges, n, hi, &|k| {
            !own_output[k] && (!own_role[k] || way_out[k])
        });
        let ret_reach = shortest_paths(&edges, n, lo, &|k| !own_role[k] || way_ret[k]);
        for (net, rises) in out_reach.iter().enumerate() {
            for rise in rises {
                let nominal = v + rise;
                outs[net].push((nominal.abs(), (zero, delivered + rise, nominal.signum())));
            }
        }
        for (net, rises) in ret_reach.iter().enumerate() {
            for rise in rises {
                rets[net].push((v.abs(), (zero, *rise, 0.0)));
            }
        }
    }
    let mut out: Vec<Vec<Role>> = vec![Vec::new(); n];
    for net in 0..n {
        let close = |a: f64, b: f64| (a - b).abs() <= 1e-9 * a.max(b);
        if let Some(low) = outs[net].iter().map(|x| x.0).min_by(f64::total_cmp) {
            out[net].push(Role {
                supply: true,
                basis: low,
                refs: outs[net]
                    .iter()
                    .filter(|x| close(x.0, low))
                    .map(|x| x.1)
                    .collect(),
            });
        }
        let mut bases: Vec<f64> = rets[net].iter().map(|x| x.0).collect();
        bases.sort_by(f64::total_cmp);
        bases.dedup_by(|a, b| close(*a, *b));
        for basis in bases {
            out[net].push(Role {
                supply: false,
                basis,
                refs: rets[net]
                    .iter()
                    .filter(|x| close(x.0, basis))
                    .map(|x| x.1)
                    .collect(),
            });
        }
    }
    out
}

fn close(a: f64, b: f64, abs: f64) -> bool {
    (a - b).abs() <= abs + 1e-6 * b.abs()
}

/// Differences between the solver and the oracle, as (what, detail).
fn compare(c: &mut Circuit) -> Vec<(&'static str, String)> {
    let problem = c.problem();
    let truth = nodal(c);
    let mut bad = Vec::new();
    let r = match solve_dc(&problem) {
        Ok(r) => r,
        Err(e) => return vec![("solve error", e.to_string())],
    };
    let mut wrong_pins = (false, false);
    for (net, s) in c.nets.iter().enumerate() {
        for k in 0..s.x.len() {
            let Some(p) = r.pins.iter().find(|p| p.pin == pin(net, k)) else {
                bad.push(("pin missing", format!("n{net} pad {k}")));
                continue;
            };
            if !close(p.voltage, truth.u[net][k], 1e-6) && !wrong_pins.0 {
                wrong_pins.0 = true;
                bad.push((
                    "voltage",
                    format!(
                        "n{net} pad {k}: {} V, expected {}",
                        p.voltage, truth.u[net][k]
                    ),
                ));
            }
            if !close(p.current, truth.i[net][k], 1e-5) && !wrong_pins.1 {
                wrong_pins.1 = true;
                bad.push((
                    "current",
                    format!(
                        "n{net} pad {k}: {} A, expected {}",
                        p.current, truth.i[net][k]
                    ),
                ));
            }
        }
    }
    if wrong_pins.0 || wrong_pins.1 {
        // the rails follow from the potentials: do not report one cause twice
        return bad;
    }
    let roles = roles(c, &truth);
    for (net, roles) in roles.iter().enumerate() {
        let rail = r.rails.iter().find(|x| x.net == key(net));
        let flagged = |kind| {
            r.violations
                .iter()
                .any(|v| v.kind == kind && v.at.net == key(net))
        };
        if (truth.j[net] / c.j_limit - 1.0).abs() > 1e-4
            && flagged(ViolationKind::CurrentDensity) != (truth.j[net] > c.j_limit)
        {
            bad.push(("density verdict", format!("n{net}: |J| = {}", truth.j[net])));
        }
        if roles.is_empty() {
            let named = r.assumptions.iter().any(|a| {
                a.code == Assumption::NET_NOT_A_RAIL && a.detail.contains(&format!("n{net}:"))
            });
            if rail.is_some() || !named {
                bad.push((
                    "no rail",
                    format!("n{net}: rail {}, named {named}", rail.is_some()),
                ));
            }
            continue;
        }
        let Some(rail) = rail else {
            bad.push(("rail missing", format!("n{net}")));
            continue;
        };
        if !close(rail.copper_power, truth.power[net], 1e-6) {
            bad.push((
                "power",
                format!(
                    "n{net}: {} W, expected {}",
                    rail.copper_power, truth.power[net]
                ),
            ));
        }
        let ratio = roles
            .iter()
            .map(|q| q.drop(&truth.u[net]) / q.basis)
            .fold(0.0, f64::max);
        if (ratio / c.limit - 1.0).abs() > 1e-4
            && flagged(ViolationKind::VoltageDrop) != (ratio > c.limit)
        {
            let what = if ratio > c.limit {
                "missed drop violation"
            } else {
                "false drop violation"
            };
            bad.push((
                what,
                format!(
                    "n{net}: {ratio:.5} of the limit's basis, limit {}, {roles:?}",
                    c.limit
                ),
            ));
        }
        // with two roles the contract leaves open which one the summary shows; the verdict above counts
        if let [only] = roles.as_slice() {
            if !close(rail.limit_basis, only.basis, 1e-9) {
                bad.push((
                    "basis",
                    format!("n{net}: {} V, expected {}", rail.limit_basis, only.basis),
                ));
            } else if !close(rail.worst_drop, only.drop(&truth.u[net]), 1e-6) {
                bad.push((
                    "worst drop",
                    format!(
                        "n{net}: {}, expected {}",
                        rail.worst_drop,
                        only.drop(&truth.u[net])
                    ),
                ));
            }
        }
    }
    bad
}

#[test]
fn random_circuits_agree_with_an_independent_nodal_analysis() {
    let mut count: BTreeMap<&str, usize> = BTreeMap::new();
    let mut shown = Vec::new();
    for seed in 1..=CASES {
        let mut c = Circuit::generate(seed);
        for (what, detail) in compare(&mut c) {
            let n = count.entry(what).or_insert(0);
            *n += 1;
            if *n <= 3 {
                shown.push(format!("seed {seed}: {what}: {detail}"));
            }
        }
    }
    assert!(
        count.is_empty(),
        "{count:?} in {CASES} circuits\n{}",
        shown.join("\n")
    );
}
