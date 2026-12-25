//! The impedance over frequency of a rail without the window: from the setup and a snapshot of the board to the
//! sweep. The board is read by `tr-pdn-ac-extract`, the numbers come from `tr-pdn-ac`; here they are joined with what
//! the user states ([`ImpedanceInput`]). Nothing is filled in: a value that neither the board nor the user gives is
//! named, and there is no sweep.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use tr_conn::Netlist;
use tr_model::{Board, ComponentId, NetId};
use tr_pdn::Material;
use tr_pdn_ac::{
    Capacitor, Pdn, PlacedCapacitor, PlacedRegulator, Regulator, Spreading, Sweep, SweepRange,
    TargetImpedance,
};
use tr_pdn_ac_extract::{
    extract, AcInput, AcRequest, BoardCapacitor, BoardPort, Dielectric, PartValues,
};
use tr_pdn_tree::impedance::{CapacitorValues, ImpedanceInput, Target};
use tr_pdn_tree::settings::{ComponentRef, PowerNetwork};
use tr_pdn_tree::{edit, problem};

use super::run::{RunError, Stage};

/// The range of a rail whose user gave none; it is shown in the empty fields.
pub const F_MIN_HZ: i64 = 10_000;
pub const F_MAX_HZ: i64 = 1_000_000_000;
/// Fine enough for resonances with a quality factor of about 40.
const PER_DECADE: u32 = 100;

/// What the numbers leave out, for the window and the tools.
pub const MODEL: &str =
    "The supply and the return are one pair of planes, taken as a rectangle of the same area.\n\
     Other layers, slots and the package and die of the load are not in the model.";

/// What is read from the board. Two equal ones on equal boards give the same [`AcInput`].
#[derive(Debug, Clone, PartialEq)]
pub struct Chosen {
    supply: NetId,
    ret: NetId,
    load: ComponentId,
    regulators: Vec<ComponentId>,
    material: Material,
    /// Capacitances of the user, by designator: they make a part a capacitor the board does not show as one.
    stated: BTreeMap<String, i64>,
}

/// The user's part of the network, with the parts by their designators of now.
#[derive(Debug, Clone, PartialEq)]
pub struct Plan {
    pub load: String,
    load_pin: Option<String>,
    /// (designator, µΩ, fH)
    regulators: Vec<(String, Option<i64>, Option<i64>)>,
    eps_r_ppm: Option<i64>,
    loss_tangent_ppm: Option<i64>,
    pub capacitors: BTreeMap<String, CapacitorValues>,
    pub range: SweepRange,
}

/// The impedance input of the board, with the board it was read from.
#[derive(Debug)]
pub struct BoardRead {
    pub board: Arc<Board>,
    chosen: Chosen,
    pub input: AcInput,
}

impl BoardRead {
    /// It is what a new reading would give.
    pub fn fits(&self, board: &Board, chosen: &Chosen) -> bool {
        self.chosen == *chosen && *self.board == *board
    }
}

/// A calculated sweep and what it was calculated from.
#[derive(Debug)]
pub struct Swept {
    pub pdn: Pdn,
    pub range: SweepRange,
    pub sweep: Sweep,
    /// The via the rail is seen from, as `U1 pin 2`.
    pub seen_from: String,
    /// Names of the capacitors, in the order of the network.
    pub capacitors: Vec<String>,
}

/// What a run gives: always the reading, and the sweep unless a value is missing.
#[derive(Debug)]
pub struct Answer {
    pub read: Arc<BoardRead>,
    pub swept: Option<Swept>,
}

pub(super) fn micro(v: i64) -> f64 {
    v as f64 / 1e6
}

pub(super) fn femto(v: i64) -> f64 {
    v as f64 / 1e15
}

/// The designator a component of the setup has now.
fn now(netlist: &Netlist, c: &ComponentRef) -> String {
    edit::component(netlist, c).map_or_else(|| c.designator.clone(), |c| c.designator.clone())
}

/// The user's values of the capacitors, by the designators of now.
pub fn given(z: &ImpedanceInput, netlist: &Netlist) -> BTreeMap<String, CapacitorValues> {
    let all = z.capacitors.iter();
    all.map(|c| (now(netlist, &c.component), c.clone()))
        .collect()
}

/// What to read and with which values. `Err`: what has to be chosen first.
pub fn prepare(
    doc: &PowerNetwork,
    z: &ImpedanceInput,
    netlist: &Netlist,
    board: &Board,
) -> Result<(Chosen, Plan), Vec<String>> {
    let mut wrong = Vec::new();
    let mut net = |id| {
        let name = &doc.net(id)?.net;
        let found = board.nets().iter().find(|n| n.name == *name);
        if found.is_none() {
            wrong.push(format!("The board has no net {name}"));
        }
        found.map(|n| n.id)
    };
    let supply = net(z.supply);
    let ret = z.ret.and_then(&mut net);
    if z.ret.is_none() {
        wrong.push("Choose the return net".into());
    }
    let mut part = |c: &ComponentRef| {
        let name = now(netlist, c);
        let found = board.component_by_designator(&name).map(|c| c.id);
        if found.is_none() {
            wrong.push(format!("The board has no part {name}"));
        }
        (name, found)
    };
    let load = z.load.as_ref().map(&mut part);
    let regulators: Vec<_> = z
        .regulators
        .iter()
        .map(|r| (part(&r.component), r))
        .collect();
    if load.is_none() {
        wrong.push("Choose the load the rail is seen from".into());
    }
    if let Some((load, _)) = &load {
        if regulators.iter().any(|((name, _), _)| name == load) {
            wrong.push(format!(
                "{load} is the load and a regulator: remove one of them"
            ));
        }
    }
    let (low, high) = range_hz(z);
    if low >= high {
        wrong.push("The lowest frequency has to be below the highest".into());
    }
    let (Some(supply), Some(ret), Some((load, Some(load_id))), true) =
        (supply, ret, load, wrong.is_empty())
    else {
        return Err(wrong);
    };
    let capacitors = given(z, netlist);
    let chosen = Chosen {
        supply,
        ret,
        load: load_id,
        regulators: regulators.iter().filter_map(|((_, id), _)| *id).collect(),
        material: problem::material(&doc.copper),
        stated: capacitors
            .iter()
            .filter_map(|(name, c)| Some((name.clone(), c.c_ff?)))
            .collect(),
    };
    let plan = Plan {
        load,
        load_pin: z.load_pin.clone(),
        regulators: regulators
            .into_iter()
            .map(|((name, _), r)| (name, r.r_uohm, r.l_fh))
            .collect(),
        eps_r_ppm: z.dielectric.eps_r_ppm,
        loss_tangent_ppm: z.dielectric.loss_tangent_ppm,
        capacitors,
        range: SweepRange {
            f_min_hz: low as f64,
            f_max_hz: high as f64,
            per_decade: PER_DECADE,
        },
    };
    Ok((chosen, plan))
}

/// Both ends of the range, with the values of the empty fields.
fn range_hz(z: &ImpedanceInput) -> (i64, i64) {
    (
        z.f_min_hz.unwrap_or(F_MIN_HZ),
        z.f_max_hz.unwrap_or(F_MAX_HZ),
    )
}

/// The target; `None` while one of its three values is not known. `rail_uv`: the voltage of the rail in the power tree.
pub fn target(t: &Target, rail_uv: Option<i64>) -> Option<TargetImpedance> {
    Some(TargetImpedance {
        supply_v: micro(t.supply_uv.or(rail_uv)?.abs()),
        ripple: micro(t.ripple_ppm?),
        step_a: micro(t.step_ua?),
    })
}

/// The values of a capacitor: those of the user before those of the board.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Values {
    pub c_f: Option<f64>,
    pub esr_ohm: Option<f64>,
    pub esl_h: Option<f64>,
}

impl Values {
    pub fn of(c: &BoardCapacitor, given: Option<&CapacitorValues>) -> Values {
        let own = |v: Option<i64>, scale: fn(i64) -> f64, board| v.map(scale).or(board);
        let g = given;
        Values {
            c_f: own(g.and_then(|g| g.c_ff), femto, c.c_f),
            esr_ohm: own(g.and_then(|g| g.esr_uohm), micro, c.esr_ohm),
            esl_h: own(g.and_then(|g| g.esl_fh), femto, c.esl_h),
        }
    }

    /// Names of the values nobody gave.
    pub fn missing(&self) -> Vec<&'static str> {
        [
            (self.c_f, "capacitance"),
            (self.esr_ohm, "ESR"),
            (self.esl_h, "ESL"),
        ]
        .into_iter()
        .filter(|(v, _)| v.is_none())
        .map(|(_, name)| name)
        .collect()
    }
}

impl Plan {
    /// The user calculates without this capacitor.
    pub fn left_out(&self, designator: &str) -> bool {
        self.capacitors.get(designator).is_some_and(|c| c.left_out)
    }

    /// The via of the load the rail is seen from.
    pub fn seen_from<'a>(&self, input: &'a AcInput) -> Option<&'a BoardPort> {
        match &self.load_pin {
            Some(pin) => input.load.iter().find(|p| p.pins.contains(pin)),
            None => input.load.first(),
        }
    }

    /// The network the numbers are calculated from. `Err`: every value that is missing.
    pub fn network(&self, input: &AcInput) -> Result<Pdn, Vec<String>> {
        let mut missing: Vec<String> = Vec::new();
        let port = self.seen_from(input);
        if port.is_none() {
            missing.push(match &self.load_pin {
                Some(pin) => format!("{} pin {pin} reaches the planes through no via", self.load),
                None => format!("{} reaches the planes through no via", self.load),
            });
        }
        let mut plane = input.plane.clone();
        plane.eps_r = self.eps_r_ppm.map(micro).or(plane.eps_r);
        plane.loss_tangent = self.loss_tangent_ppm.map(micro).or(plane.loss_tangent);
        if plane.eps_r.is_none() {
            missing.push("Permittivity between the planes missing".into());
        }
        if plane.loss_tangent.is_none() {
            missing.push("Loss tangent between the planes missing".into());
        }
        let mut regulators = Vec::new();
        for (name, r, l) in &self.regulators {
            let ports: Vec<_> = input
                .regulators
                .iter()
                .filter(|p| p.designator == *name)
                .collect();
            if ports.is_empty() {
                missing.push(format!("{name} reaches the planes through no via"));
            }
            for (v, what) in [
                (r, "output resistance missing"),
                (l, "output inductance missing"),
            ] {
                if v.is_none() {
                    missing.push(format!("{name}: {what}"));
                }
            }
            if let (Some(r), Some(l)) = (r, l) {
                // several vias share the current: together they are the output the user described
                let n = ports.len() as f64;
                regulators.extend(ports.iter().map(|p| PlacedRegulator {
                    regulator: Regulator {
                        r_ohm: micro(*r) * n,
                        l_h: femto(*l) * n,
                    },
                    port: p.port,
                }));
            }
        }
        let mut capacitors = Vec::new();
        // parts that miss the same values share a line
        let mut open: BTreeMap<String, Vec<&str>> = BTreeMap::new();
        for c in self.used(input) {
            let v = Values::of(c, self.capacitors.get(&c.designator));
            let (Some(c_f), Some(esr_ohm), Some(esl_h)) = (v.c_f, v.esr_ohm, v.esl_h) else {
                let what = v.missing().join(", ");
                open.entry(what).or_default().push(&c.designator);
                continue;
            };
            capacitors.push(PlacedCapacitor {
                part: Capacitor {
                    name: si(c_f, "F"),
                    c_f,
                    esr_ohm,
                    esl_h,
                },
                port: c.port,
                mount_l_h: c.mount_l_h,
            });
        }
        for (what, names) in open {
            missing.push(format!("{}: {what} missing", list(&names)));
        }
        match (plane.pair(), port) {
            (Some(pair), Some(port)) if missing.is_empty() => Ok(Pdn {
                spreading: Spreading::Planes(pair),
                observe: port.port,
                regulators,
                capacitors,
            }),
            _ => Err(missing),
        }
    }

    /// The capacitors the network has: fitted and not left out.
    pub fn used<'a>(&'a self, input: &'a AcInput) -> impl Iterator<Item = &'a BoardCapacitor> {
        let all = input.capacitors.iter();
        all.filter(|c| c.fitted && !self.left_out(&c.designator))
    }
}

/// `C1, C2, C3 and 14 more`.
pub fn list(names: &[&str]) -> String {
    const MOST: usize = 4;
    match names.len() {
        0..=MOST => names.join(", "),
        n => format!("{} and {} more", names[..MOST - 1].join(", "), n - MOST + 1),
    }
}

/// `U1 pin 2`, `U1 pins 2, 3`.
pub fn port_name(p: &BoardPort) -> String {
    let word = if p.pins.len() == 1 { "pin" } else { "pins" };
    let pins: Vec<&str> = p.pins.iter().map(String::as_str).collect();
    format!("{} {word} {}", p.designator, list(&pins))
}

/// Reads the board, unless `known` is that reading already, and calculates the sweep. `None`: cancelled.
pub fn calculate(
    board: Arc<Board>,
    (chosen, plan): (Chosen, Plan),
    known: Option<Arc<BoardRead>>,
    cancel: &AtomicBool,
    stage: &dyn Fn(Stage),
) -> Option<Result<Answer, RunError>> {
    let stopped = || cancel.load(Ordering::Relaxed);
    let plain = |text: String| Some(Err(RunError { text, way: None }));
    let read = match known {
        Some(r) => r,
        None => {
            stage(Stage::Planes);
            let request = AcRequest {
                supply: chosen.supply,
                ret: chosen.ret,
                load: Some(chosen.load),
                regulators: chosen.regulators.clone(),
                material: chosen.material,
                dielectric: Dielectric::default(),
                parts: chosen
                    .stated
                    .iter()
                    .map(|(name, c)| {
                        let c_f = Some(femto(*c));
                        (
                            name.clone(),
                            PartValues {
                                c_f,
                                ..PartValues::default()
                            },
                        )
                    })
                    .collect(),
            };
            let input = match extract(&board, &request) {
                Ok(i) => i,
                Err(e) => return plain(sentence(&e.to_string())),
            };
            Arc::new(BoardRead {
                board,
                chosen,
                input,
            })
        }
    };
    if stopped() {
        return None;
    }
    let Ok(pdn) = plan.network(&read.input) else {
        return Some(Ok(Answer { read, swept: None }));
    };
    stage(Stage::Frequencies);
    let sweep = match pdn.sweep_unless(plan.range, &stopped) {
        Ok(s) => s?,
        Err(e) => return plain(sentence(&e.to_string())),
    };
    let swept = Swept {
        seen_from: plan
            .seen_from(&read.input)
            .map(port_name)
            .unwrap_or_default(),
        capacitors: plan
            .used(&read.input)
            .map(|c| c.designator.clone())
            .collect(),
        range: plan.range,
        pdn,
        sweep,
    };
    Some(Ok(Answer {
        read,
        swept: Some(swept),
    }))
}

/// A text of the calculation as a sentence of its own.
pub fn sentence(text: &str) -> String {
    let mut c = text.chars();
    let first = c.next().map(|f| f.to_uppercase().collect::<String>());
    format!("{}{}", first.unwrap_or_default(), c.as_str())
}

/// The parts of the design with a pin on both nets: what can be the load or a regulator. The ones with more pins
/// there come first, capacitors have two.
pub fn parts_between(netlist: &Netlist, supply: &str, ret: &str) -> Vec<ComponentRef> {
    let pins = |net: &str| {
        let mut count: BTreeMap<&str, usize> = BTreeMap::new();
        for n in netlist.nets.iter().filter(|n| n.name == net) {
            for p in &n.pins {
                *count.entry(p.designator.as_str()).or_default() += 1;
            }
        }
        count
    };
    let (supply, ret) = (pins(supply), pins(ret));
    let both: BTreeSet<&str> = supply
        .keys()
        .copied()
        .filter(|d| ret.contains_key(d))
        .collect();
    let mut out: Vec<(usize, ComponentRef)> = netlist
        .components
        .iter()
        .filter(|c| both.contains(c.designator.as_str()))
        .map(|c| {
            let d = c.designator.as_str();
            (supply[d] + ret[d], edit::component_ref(c))
        })
        .collect();
    out.sort_by(|a, b| {
        let natural = || tr_conn::natural(&a.1.designator, &b.1.designator);
        b.0.cmp(&a.0).then_with(natural)
    });
    out.dedup_by(|a, b| a.1 == b.1);
    out.into_iter().map(|(_, c)| c).collect()
}

/// A quantity with a prefix and up to four digits: `82.5 mOhm`.
pub fn si(v: f64, unit: &str) -> String {
    const PREFIXES: [(f64, &str); 9] = [
        (1e9, "G"),
        (1e6, "M"),
        (1e3, "k"),
        (1.0, ""),
        (1e-3, "m"),
        (1e-6, "µ"),
        (1e-9, "n"),
        (1e-12, "p"),
        (1e-15, "f"),
    ];
    if v == 0.0 || !v.is_finite() {
        return format!("{v} {unit}");
    }
    // the value as it will be written decides: 999.96 is 1.000 k
    let digits = |x: f64| {
        let whole = x.abs().log10().floor().max(0.0) as usize;
        format!("{x:.*}", 3usize.saturating_sub(whole))
    };
    let last = PREFIXES[PREFIXES.len() - 1];
    let (factor, prefix) = PREFIXES
        .into_iter()
        .find(|(f, _)| v.abs() >= f * 0.99995)
        .unwrap_or(last);
    let text = digits(v / factor);
    let text = match text.contains('.') {
        true => text.trim_end_matches('0').trim_end_matches('.'),
        false => &text,
    };
    format!("{text} {prefix}{unit}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quantities_have_a_prefix_and_four_digits() {
        for (v, want) in [
            (0.0825, "82.5 mOhm"),
            (1.0, "1 Ohm"),
            (0.99999, "1 Ohm"),
            (1234.56, "1.235 kOhm"),
            (300.0, "300 Ohm"),
            (4.7e-7, "470 nOhm"),
            (0.0, "0 Ohm"),
        ] {
            assert_eq!(si(v, "Ohm"), want);
        }
    }

    #[test]
    fn long_lists_are_cut() {
        assert_eq!(list(&["C1", "C2", "C3", "C4"]), "C1, C2, C3, C4");
        assert_eq!(
            list(&["C1", "C2", "C3", "C4", "C5"]),
            "C1, C2, C3 and 2 more"
        );
    }

    #[test]
    fn the_target_needs_all_three_values() {
        let t = |supply_uv, ripple_ppm, step_ua| Target {
            supply_uv,
            ripple_ppm,
            step_ua,
        };
        assert_eq!(target(&t(None, Some(50_000), Some(2_000_000)), None), None);
        assert_eq!(target(&t(Some(1), None, Some(1)), Some(1)), None);
        // 3.3 V · 5 % / 2 A
        let z = target(&t(None, Some(50_000), Some(2_000_000)), Some(-3_300_000)).unwrap();
        assert!((z.ohms().unwrap() - 0.0825).abs() < 1e-12);
    }
}
