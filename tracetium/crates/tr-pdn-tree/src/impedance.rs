//! What the user states for the impedance over frequency of a rail: the return, the load it is seen from, the
//! regulators, the values the board does not hold and the target.
//!
//! As in [`crate::settings`] the numbers are integers of a small unit and `None` means "not given": it is asked for
//! or taken from the board where the user can see it, never guessed. The plane pair and the places of the parts are
//! read from the board each time and are not stored.

use std::collections::BTreeSet;

use tr_model::our_id::OurId;

use crate::settings::{
    in_range, not_empty, ComponentRef, ErrorKind, NetRole, PowerNetwork, SettingsError, MAX_VALUE,
};

/// Largest frequency of a range, 1 THz.
const MAX_HZ: i64 = 1_000_000_000_000;

/// The impedance input of one supply net.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImpedanceInput {
    pub supply: OurId,
    pub ret: Option<OurId>,
    /// The component whose supply is examined.
    pub load: Option<ComponentRef>,
    /// The pin of the load the rail is seen from. `None`: the first one that reaches the planes.
    pub load_pin: Option<String>,
    pub regulators: Vec<OutputModel>,
    pub dielectric: DielectricValues,
    /// Only parts with a value of the user or left out by the user; the others are found on the board.
    pub capacitors: Vec<CapacitorValues>,
    pub target: Target,
    /// Parts the capacitor proposal may use beside the ones on the rail.
    pub candidates: Vec<CandidatePart>,
    /// The frequency range in Hz.
    pub f_min_hz: Option<i64>,
    pub f_max_hz: Option<i64>,
}

/// The output of a regulator for small changes of the current: a resistance and an inductance in series.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutputModel {
    pub component: ComponentRef,
    pub r_uohm: Option<i64>,
    /// In fH.
    pub l_fh: Option<i64>,
}

/// Values of the dielectric between the planes that replace those of the layer stack, in millionths.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct DielectricValues {
    pub eps_r_ppm: Option<i64>,
    pub loss_tangent_ppm: Option<i64>,
}

/// Values of one capacitor that replace what its texts say.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CapacitorValues {
    pub component: ComponentRef,
    /// Capacitance under operating conditions, in fF.
    pub c_ff: Option<i64>,
    pub esr_uohm: Option<i64>,
    /// In fH.
    pub esl_fh: Option<i64>,
    /// The user calculates without this part.
    pub left_out: bool,
}

/// A capacitor to choose for the proposal.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CandidatePart {
    /// The user's name for it, one of its kind per rail.
    pub name: String,
    /// Capacitance under operating conditions, in fF.
    pub c_ff: Option<i64>,
    pub esr_uohm: Option<i64>,
    /// In fH.
    pub esl_fh: Option<i64>,
}

/// What the impedance has to stay below: the allowed ripple divided by the current step of the load.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Target {
    /// Size of the supply voltage in µV. `None`: the voltage of the rail in the power tree.
    pub supply_uv: Option<i64>,
    pub ripple_ppm: Option<i64>,
    pub step_ua: Option<i64>,
}

impl ImpedanceInput {
    /// The input of a supply net with nothing given.
    pub fn new(supply: OurId) -> ImpedanceInput {
        ImpedanceInput {
            supply,
            ret: None,
            load: None,
            load_pin: None,
            regulators: Vec::new(),
            dielectric: DielectricValues::default(),
            capacitors: Vec::new(),
            candidates: Vec::new(),
            target: Target::default(),
            f_min_hz: None,
            f_max_hz: None,
        }
    }

    /// Every number with the end of its path and its range.
    fn numbers(&self) -> Vec<(String, Option<i64>, i64, i64)> {
        let (d, t) = (&self.dielectric, &self.target);
        let mut out = vec![
            (
                "dielectric.eps_r_ppm".to_string(),
                d.eps_r_ppm,
                1_000_000,
                MAX_VALUE,
            ),
            (
                "dielectric.loss_tangent_ppm".into(),
                d.loss_tangent_ppm,
                0,
                1_000_000,
            ),
            ("target.supply_uv".into(), t.supply_uv, 1, MAX_VALUE),
            ("target.ripple_ppm".into(), t.ripple_ppm, 1, 1_000_000),
            ("target.step_ua".into(), t.step_ua, 1, MAX_VALUE),
            ("f_min_hz".into(), self.f_min_hz, 1, MAX_HZ),
            ("f_max_hz".into(), self.f_max_hz, 1, MAX_HZ),
        ];
        for (i, r) in self.regulators.iter().enumerate() {
            out.push((format!("regulators[{i}].r_uohm"), r.r_uohm, 1, MAX_VALUE));
            out.push((format!("regulators[{i}].l_fh"), r.l_fh, 0, MAX_VALUE));
        }
        let on_board = self.capacitors.iter().enumerate();
        let on_board =
            on_board.map(|(i, c)| (format!("capacitors[{i}]"), c.c_ff, c.esr_uohm, c.esl_fh));
        let to_choose = self.candidates.iter().enumerate();
        let to_choose =
            to_choose.map(|(i, c)| (format!("candidates[{i}]"), c.c_ff, c.esr_uohm, c.esl_fh));
        for (at, c_ff, esr_uohm, esl_fh) in on_board.chain(to_choose) {
            out.push((format!("{at}.c_ff"), c_ff, 1, MAX_VALUE));
            out.push((format!("{at}.esr_uohm"), esr_uohm, 1, MAX_VALUE));
            out.push((format!("{at}.esl_fh"), esl_fh, 0, MAX_VALUE));
        }
        out
    }
}

fn by_name(c: &ComponentRef) -> (&String, &Option<String>) {
    (&c.designator, &c.source_key)
}

impl PowerNetwork {
    /// The impedance input of a supply net.
    pub fn impedance_of(&self, supply: OurId) -> Option<&ImpedanceInput> {
        self.impedance.iter().find(|i| i.supply == supply)
    }

    /// Lets go of nets that no longer have their role: the input of a net that is no supply goes, a return that is no
    /// ground is open again. Called where a net is taken out or changes its role.
    pub fn release_impedance_nets(&mut self) {
        let of = |role| -> BTreeSet<OurId> {
            let nets = self.nets.iter().filter(|n| n.role == role);
            nets.map(|n| n.id).collect()
        };
        let (supplies, grounds) = (of(NetRole::Supply), of(NetRole::Ground));
        self.impedance.retain(|i| supplies.contains(&i.supply));
        for i in &mut self.impedance {
            i.ret = i.ret.filter(|r| grounds.contains(r));
        }
    }

    pub(crate) fn normalize_impedance(&mut self) {
        self.impedance.sort_by_key(|i| i.supply);
        for i in &mut self.impedance {
            i.regulators
                .sort_by(|a, b| by_name(&a.component).cmp(&by_name(&b.component)));
            i.capacitors
                .sort_by(|a, b| by_name(&a.component).cmp(&by_name(&b.component)));
            i.candidates.sort_by(|a, b| a.name.cmp(&b.name));
        }
    }

    /// Known nets, no net and no part twice, values in range.
    pub(crate) fn validate_impedance(&self) -> Result<(), SettingsError> {
        let mut supplies = BTreeSet::new();
        for (i, z) in self.impedance.iter().enumerate() {
            let at = format!("impedance[{i}]");
            let fault = |kind, end: &str, text: &str| {
                Err(SettingsError::new(kind, &format!("{at}.{end}"), text))
            };
            for (key, net) in [("supply", Some(z.supply)), ("return", z.ret)] {
                match net.map(|id| self.net(id).map(|n| n.role)) {
                    Some(None) => {
                        let text = "no net of the document has this ID";
                        return fault(ErrorKind::Reference, key, text);
                    }
                    Some(Some(NetRole::NotPower)) => {
                        let text = "the net is marked as not a power net";
                        return fault(ErrorKind::Value, key, text);
                    }
                    _ => {}
                }
            }
            if !supplies.insert(z.supply) {
                let text = "the supply net has an input already";
                return fault(ErrorKind::Duplicate, "supply", text);
            }
            if z.ret == Some(z.supply) {
                let text = "supply and return are the same net";
                return fault(ErrorKind::Value, "return", text);
            }
            if let Some(c) = &z.load {
                not_empty(&c.designator, &format!("{at}.load.designator"))?;
            }
            if let Some(pin) = &z.load_pin {
                not_empty(pin, &format!("{at}.load_pin"))?;
                if z.load.is_none() {
                    let text = "a pin without the load it belongs to";
                    return fault(ErrorKind::Value, "load_pin", text);
                }
            }
            let mut names = BTreeSet::new();
            for (k, c) in z.candidates.iter().enumerate() {
                let field = format!("candidates[{k}].name");
                not_empty(&c.name, &format!("{at}.{field}"))?;
                if !names.insert(&c.name) {
                    let text = format!("the part \"{}\" is listed twice", c.name);
                    return fault(ErrorKind::Duplicate, &field, &text);
                }
            }
            let regulators: Vec<&ComponentRef> =
                z.regulators.iter().map(|r| &r.component).collect();
            let capacitors: Vec<&ComponentRef> =
                z.capacitors.iter().map(|c| &c.component).collect();
            for (key, parts) in [("regulators", regulators), ("capacitors", capacitors)] {
                let mut seen = BTreeSet::new();
                for (k, c) in parts.into_iter().enumerate() {
                    let field = format!("{key}[{k}].component.designator");
                    not_empty(&c.designator, &format!("{at}.{field}"))?;
                    if !seen.insert(by_name(c)) {
                        let text = format!("the component \"{}\" is listed twice", c.designator);
                        return fault(ErrorKind::Duplicate, &field, &text);
                    }
                }
            }
            for (end, value, low, high) in z.numbers() {
                in_range(value, &(low..=high), &format!("{at}.{end}"))?;
            }
            if let (Some(low), Some(high)) = (z.f_min_hz, z.f_max_hz) {
                if low >= high {
                    let text = "the highest frequency has to be above the lowest";
                    return fault(ErrorKind::Value, "f_max_hz", text);
                }
            }
        }
        Ok(())
    }
}
