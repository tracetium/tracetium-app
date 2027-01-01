//! The impedance network of `tr-pdn-ac` against every AC case.

use tr_pdn_ac::{
    design, via_pair_inductance, Capacitor, Complex64, DesignInput, Extremum, Pdn, PlacedCapacitor,
    PlacedRegulator, PlanePair, Port, Regulator, Site, Spreading, SweepRange, TargetImpedance,
};
use tr_pdn_cases::{all, AcModel, Branch, Expected, Model, PlanePort, Quantity, Target, ViaPair};

fn port(at: [f64; 2]) -> Port {
    Port {
        x_m: at[0],
        y_m: at[1],
        radius_m: 1e-4,
    }
}

fn capacitor(b: &Branch) -> Capacitor {
    Capacitor {
        name: b.id.clone(),
        c_f: b.c_f.expect("a capacitor"),
        esr_ohm: b.r_ohm,
        esl_h: b.l_h,
    }
}

fn loop_inductance(v: &ViaPair) -> f64 {
    via_pair_inductance(v.length_m, v.diameter_m, v.spacing_m).expect("a valid via pair")
}

fn mount(b: &Branch) -> f64 {
    b.mount.as_ref().map_or(0.0, loop_inductance)
}

fn resistor(r_ohm: f64, l_h: f64, at: [f64; 2]) -> PlacedRegulator {
    PlacedRegulator {
        regulator: Regulator { r_ohm, l_h },
        port: port(at),
    }
}

/// The branches on one node.
fn network(branches: &[Branch]) -> Pdn {
    let mut pdn = Pdn {
        spreading: Spreading::Lumped { c_f: 0.0 },
        observe: port([0.0; 2]),
        regulators: Vec::new(),
        capacitors: Vec::new(),
    };
    for b in branches {
        for _ in 0..b.count {
            if b.c_f.is_some() {
                pdn.capacitors.push(PlacedCapacitor {
                    part: capacitor(b),
                    port: port([0.0; 2]),
                    mount_l_h: mount(b),
                });
            } else {
                let regulator = resistor(b.r_ohm, b.l_h, [0.0; 2]);
                pdn.regulators.push(regulator);
            }
        }
    }
    pdn
}

fn impedance(pdn: &Pdn, f_hz: f64) -> Complex64 {
    pdn.impedance(f_hz).expect("a valid network")
}

/// The highest peak of the sweep between the two series resonances.
fn antiresonance(branches: &[Branch]) -> f64 {
    let own = |b: &Branch| capacitor(b).resonance_hz(mount(b));
    let (a, b) = (own(&branches[0]), own(&branches[1]));
    let range = SweepRange {
        f_min_hz: a.min(b),
        f_max_hz: a.max(b),
        per_decade: 200,
    };
    let sweep = network(branches).sweep(range).expect("a valid sweep");
    let peaks = sweep
        .points
        .iter()
        .filter(|p| p.extremum == Some(Extremum::Peak));
    let top = peaks.max_by(|a, b| a.z.norm().total_cmp(&b.z.norm()));
    top.expect("a peak between the resonances").f_hz
}

fn planes(p: &tr_pdn_cases::PlanePair) -> PlanePair {
    assert!(p.lossless_conductors, "the cases have no conductor loss");
    PlanePair {
        a_m: p.size_m[0],
        b_m: p.size_m[1],
        separation_m: p.separation_m,
        eps_r: p.eps_r,
        loss_tangent: p.tan_delta,
        copper_m: 35e-6,
        // copper conducts 5.8e7 S/m: so much more is no loss
        sigma_s_per_m: 5.8e25,
    }
}

/// The network answers what one point sees, so the transfer impedance comes from there: a resistor r at `b` changes
/// the impedance seen at `a` by Zab² / (Zbb + r). The square leaves the sign open; `like` decides it.
fn transfer(
    pair: &PlanePair,
    a: &PlanePort,
    b: &PlanePort,
    f_hz: f64,
    like: Complex64,
) -> Complex64 {
    let seen = |at: &PlanePort, loads: Vec<PlacedRegulator>| {
        let pdn = Pdn {
            spreading: Spreading::Planes(*pair),
            observe: port(at.at),
            regulators: loads,
            capacitors: Vec::new(),
        };
        impedance(&pdn, f_hz)
    };
    let r = 0.05;
    let loaded = seen(a, vec![resistor(r, 0.0, b.at)]);
    let z = ((seen(a, Vec::new()) - loaded) * (seen(b, Vec::new()) + r)).sqrt();
    if (z - like).norm() < (z + like).norm() {
        z
    } else {
        -z
    }
}

fn target_ohm(t: &Target) -> f64 {
    let target = TargetImpedance {
        supply_v: t.rail_v,
        ripple: t.ripple_fraction,
        step_a: t.step_a,
    };
    target.ohms().expect("a valid target")
}

/// How many capacitors the design adds to meet the target.
fn capacitors_added(t: &Target) -> usize {
    let mut pdn = network(&[]);
    // a rail needs something on it: next to no load
    pdn.regulators.push(resistor(1e6, 0.0, [0.0; 2]));
    let site = |k: usize| Site {
        name: format!("S{k}"),
        port: port([0.0; 2]),
        mount_l_h: 0.0,
    };
    let input = DesignInput {
        pdn,
        target_ohm: target_ohm(t),
        range: SweepRange {
            f_min_hz: t.band_hz[0],
            f_max_hz: t.band_hz[1],
            per_decade: 50,
        },
        parts: vec![capacitor(&t.capacitor)],
        sites: (0..20).map(site).collect(),
        max_added: 20,
    };
    let done = design(&input).expect("a valid design");
    assert!(done.met, "the target is met");
    done.count_per_part.iter().sum()
}

fn measure(model: &AcModel, quantity: &Quantity, want: Complex64) -> Option<Complex64> {
    let real = |v: f64| Some(Complex64::new(v, 0.0));
    match (model, quantity) {
        (AcModel::Parallel(b), Quantity::Impedance { f_hz }) => Some(impedance(&network(b), *f_hz)),
        (AcModel::Parallel(b), Quantity::SeriesResonanceHz) => {
            real(capacitor(&b[0]).resonance_hz(mount(&b[0])))
        }
        (AcModel::Parallel(b), Quantity::AntiresonanceHz) => real(antiresonance(b)),
        (AcModel::PlanePair(p), Quantity::PlaneCapacitanceF) => real(planes(p).capacitance_f()),
        (AcModel::PlanePair(p), Quantity::FirstPlaneResonanceHz) => {
            let pair = planes(p);
            real(pair.mode_hz(1, 0).min(pair.mode_hz(0, 1)))
        }
        (AcModel::PlanePair(p), Quantity::TransferImpedance { from, to, f_hz }) => {
            let at = |id: &str| p.ports.iter().find(|q| q.id == id);
            Some(transfer(&planes(p), at(from)?, at(to)?, *f_hz, want))
        }
        (AcModel::ViaPair(v), Quantity::LoopInductanceH) => real(loop_inductance(v)),
        (AcModel::Target(t), Quantity::TargetImpedanceOhm) => real(target_ohm(t)),
        (AcModel::Target(t), Quantity::CapacitorCount) => {
            real(u32::try_from(capacitors_added(t)).map(f64::from).ok()?)
        }
        _ => None,
    }
}

#[test]
fn the_network_gives_the_expected_values_of_every_ac_case() {
    let (mut values, mut bad) = (0, Vec::new());
    for c in all().expect("every case file parses") {
        let Model::Ac(model) = &c.model else { continue };
        for e in &c.expected {
            let (quantity, want) = match e {
                Expected::Complex(v) => (&v.quantity, Complex64::new(v.re, v.im)),
                Expected::Real(v) => (&v.quantity, Complex64::new(v.value, 0.0)),
                Expected::Error(_) => panic!("{}: no AC case is refused", c.id),
            };
            values += 1;
            let off = match measure(model, quantity, want) {
                Some(got) => e.deviation(got.re, got.im),
                None => Some("not measured".into()),
            };
            bad.extend(off.map(|o| format!("{}: {quantity:?}: {o}", c.id)));
        }
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
    assert!(values >= 25, "{values} values");
}
