//! The settings document of the power network analysis: which nets carry power, and the sources, regulators, loads
//! and series parts on them. It is the user's own data beside the project; nothing is written into project files.
//!
//! Values are integers of a small unit (µV, µA, nA, µΩ, ppm), so the file has one exact text form
//! ([`crate::settings_file`]). A value the user has not given is `None`: it is reported, never guessed. Only the limits
//! start with an estimate, which stays marked as one until the user confirms or changes it ([`Limit`]).
//!
//! Nets are found again by name and components by their link to the schematic, then by designator. The pins of every
//! terminal are stored too, so a renamed net is noticed instead of silently matched to something else.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use tr_model::assembly::pin_order;
use tr_model::our_id::{self, IdKind, IdSource, OurId};

use crate::impedance::ImpedanceInput;

/// A settings document.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PowerNetwork {
    pub id: OurId,
    /// The board document as the project names it; `None`: not chosen yet.
    pub board: Option<String>,
    pub limits: Limits,
    pub copper: Copper,
    pub detail: Detail,
    pub nets: Vec<PowerNet>,
    pub devices: Vec<PowerDevice>,
    /// Components on a supply net that the user left out on purpose ([`crate::check`] does not ask for them again).
    pub ignored: Vec<ComponentRef>,
    /// What the user states for the impedance over frequency, one entry per supply net.
    pub impedance: Vec<ImpedanceInput>,
}

/// Physical data of the copper that the board does not hold.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Copper {
    /// Copper temperature in thousandths of °C. `None`: not given, [`ASSUMED_TEMPERATURE_MC`] is assumed.
    pub temperature_mc: Option<i64>,
    /// Thickness of the copper on hole walls in nm. `None`: not given; it is needed where a hole carries current.
    pub plating_nm: Option<i64>,
}

/// The copper temperature taken when none is given: 20 °C, where the conductivity of copper is defined.
pub const ASSUMED_TEMPERATURE_MC: i64 = 20_000;

/// How fine the copper is divided for the computation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum Detail {
    Coarse,
    #[default]
    Normal,
    Fine,
}

/// One limit of [`Limits`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Limit {
    /// Filled in by the program ([`LIMIT_ESTIMATES`]) and not confirmed by the user. The number is stored, so a later
    /// version with other estimates does not change the verdict of an old document.
    Estimate(i64),
    /// Entered or confirmed by the user, also when the number equals the estimate.
    Set(i64),
    /// Emptied by the user on purpose: not checked.
    Off,
}

impl Limit {
    /// The number to check against; `None` = not checked.
    pub fn value(self) -> Option<i64> {
        match self {
            Limit::Estimate(v) | Limit::Set(v) => Some(v),
            Limit::Off => None,
        }
    }

    /// The user has not confirmed the number.
    pub fn is_estimate(self) -> bool {
        matches!(self, Limit::Estimate(_))
    }

    /// The estimate taken over as the user's own value; anything else stays as it is.
    pub fn confirmed(self) -> Limit {
        match self {
            Limit::Estimate(v) => Limit::Set(v),
            other => other,
        }
    }
}

/// What a result is checked against. A new document starts with the estimates of [`LIMIT_ESTIMATES`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    /// Largest voltage drop in millionths of the rail voltage.
    pub max_drop_ppm: Limit,
    /// Largest current density in copper, A/m².
    pub max_current_density: Limit,
    /// Largest current through one via or plated hole, µA.
    pub max_barrel_current_ua: Limit,
}

/// The estimate of one limit and where it comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LimitEstimate {
    /// The stored key, also the name of the field in [`Limits`].
    pub key: &'static str,
    /// In the unit of the key.
    pub value: i64,
    /// For hover texts and reports.
    pub reason: &'static str,
}

const DROP: LimitEstimate = LimitEstimate {
    key: "max_drop_ppm",
    value: 25_000,
    reason: "2.5 %: typical allowed voltage variation at the pins of a processor (TI SPRAC76, section 4); half of a \
             ±5 % supply tolerance, the rest is left for the source and for ripple",
};
const DENSITY: LimitEstimate = LimitEstimate {
    key: "max_current_density",
    value: 30_000_000,
    reason: "30 A/mm²: IPC-2221 fit for an inner layer and 10 °C rise, track 1 mm wide and 35 µm thick, rounded \
             down; wide copper needs a lower limit",
};
const BARREL: LimitEstimate = LimitEstimate {
    key: "max_barrel_current_ua",
    value: 800_000,
    reason: "0.8 A: IPC-2221 fit for an inner layer and 10 °C rise, wall of a 0.3 mm hole with 25 µm plating, \
             rounded down; a larger via carries more",
};

/// The estimates a new document is filled in with, in the order of [`Limits`]. The values are a proposal
/// (UNVERIFIED on real boards) and no substitute for the data sheet of the load.
pub const LIMIT_ESTIMATES: [LimitEstimate; 3] = [DROP, DENSITY, BARREL];

impl Default for Limits {
    /// Every limit is its estimate.
    fn default() -> Limits {
        Limits {
            max_drop_ppm: Limit::Estimate(DROP.value),
            max_current_density: Limit::Estimate(DENSITY.value),
            max_barrel_current_ua: Limit::Estimate(BARREL.value),
        }
    }
}

impl Limits {
    /// Every limit with its estimate, in the order of [`LIMIT_ESTIMATES`].
    pub fn entries(&self) -> [(LimitEstimate, Limit); 3] {
        [
            (DROP, self.max_drop_ppm),
            (DENSITY, self.max_current_density),
            (BARREL, self.max_barrel_current_ua),
        ]
    }
}

/// What the user decided about a net.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum NetRole {
    /// A supply rail, positive or negative.
    Supply,
    /// The return of the rails.
    Ground,
    /// Not a power net: the proposal was refused and is not made again.
    NotPower,
}

/// A net the user decided about.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PowerNet {
    pub id: OurId,
    /// Net name in the compiled netlist.
    pub net: String,
    pub role: NetRole,
}

/// The component a device stands for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ComponentRef {
    pub designator: String,
    /// The component's link to the schematic, kept as read. `None`: only the designator is known.
    pub source_key: Option<String>,
}

/// Pins of the device's component on one net.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pins {
    /// [`PowerNet::id`].
    pub net: OurId,
    /// Pin designators.
    pub pins: Vec<String>,
}

/// The current of a load.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LoadCurrent {
    /// µA of the whole load, shared by its supply pins.
    Total(Option<i64>),
    /// µA of every supply pin; `None` = not given yet.
    PerPin(Vec<(String, Option<i64>)>),
}

/// How a regulator draws its input current.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RegulatorInput {
    /// Switching: output power / input power in millionths.
    Efficiency { ppm: Option<i64> },
    /// Linear: output current plus this own consumption in nA.
    Bias { na: Option<i64> },
}

/// What a device does, with its terminals.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DeviceKind {
    /// `v_uv` µV from `neg` to `pos` behind `r_out_uohm` µΩ.
    Source {
        v_uv: Option<i64>,
        r_out_uohm: Option<i64>,
        pos: Pins,
        neg: Pins,
    },
    Regulator {
        v_out_uv: Option<i64>,
        r_out_uohm: Option<i64>,
        input: RegulatorInput,
        in_pos: Pins,
        in_neg: Pins,
        out_pos: Pins,
        out_neg: Pins,
    },
    Load {
        current: LoadCurrent,
        pos: Pins,
        neg: Pins,
    },
    /// A series part: `r_uohm` µΩ and a fixed drop of `v_drop_uv` µV from `a` to `b`.
    Series {
        r_uohm: Option<i64>,
        v_drop_uv: Option<i64>,
        a: Pins,
        b: Pins,
    },
}

/// A device on the power nets.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PowerDevice {
    pub id: OurId,
    pub component: ComponentRef,
    pub kind: DeviceKind,
    /// The most a source or a regulator can deliver, µA, to compare with its loads. `None`: not given, which stops
    /// nothing. Other kinds have none.
    pub max_current_ua: Option<i64>,
}

/// The class of a [`SettingsError`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ErrorKind {
    /// The text is not JSON.
    Syntax,
    /// The text is over a size limit.
    TooLarge,
    /// The file is not a settings document of the power network analysis.
    Format,
    /// The file is of a newer format version.
    Version,
    /// A key is missing.
    Missing,
    /// The format has no such key.
    UnknownField,
    /// A key, an ID, a net or a pin is there twice.
    Duplicate,
    /// A value of the wrong type.
    Type,
    /// A value outside its range.
    Value,
    /// An ID that names nothing in the document.
    Reference,
}

/// Why a document is not valid or a text is not a document.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SettingsError {
    pub kind: ErrorKind,
    /// Where, e.g. `devices[2].pos.net`; empty for the whole document.
    pub field: String,
    /// Line of the text (from 1) when a text was read.
    pub line: Option<u32>,
    pub message: String,
}

impl SettingsError {
    pub(crate) fn new(kind: ErrorKind, field: &str, message: impl Into<String>) -> SettingsError {
        SettingsError {
            kind,
            field: field.to_string(),
            line: None,
            message: message.into(),
        }
    }
}

impl fmt::Display for SettingsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let Some(line) = self.line {
            write!(f, "line {line}: ")?;
        }
        if !self.field.is_empty() {
            write!(f, "{}: ", self.field)?;
        }
        f.write_str(&self.message)
    }
}

impl std::error::Error for SettingsError {}

impl NetRole {
    pub(crate) const ALL: [NetRole; 3] = [NetRole::Supply, NetRole::Ground, NetRole::NotPower];

    /// The stored word.
    pub fn as_str(self) -> &'static str {
        match self {
            NetRole::Supply => "supply",
            NetRole::Ground => "ground",
            NetRole::NotPower => "not_power",
        }
    }
}

impl Detail {
    /// Every choice, from the least to the most work.
    pub const ALL: [Detail; 3] = [Detail::Coarse, Detail::Normal, Detail::Fine];

    /// The stored word.
    pub fn as_str(self) -> &'static str {
        match self {
            Detail::Coarse => "coarse",
            Detail::Normal => "normal",
            Detail::Fine => "fine",
        }
    }
}

impl DeviceKind {
    /// A source or a regulator: the kinds that can have [`PowerDevice::max_current_ua`].
    pub fn delivers(&self) -> bool {
        matches!(
            self,
            DeviceKind::Source { .. } | DeviceKind::Regulator { .. }
        )
    }

    /// The stored word.
    pub fn as_str(&self) -> &'static str {
        match self {
            DeviceKind::Source { .. } => "source",
            DeviceKind::Regulator { .. } => "regulator",
            DeviceKind::Load { .. } => "load",
            DeviceKind::Series { .. } => "series",
        }
    }

    /// Every terminal with its stored key.
    pub fn terminals(&self) -> Vec<(&'static str, &Pins)> {
        match self {
            DeviceKind::Source { pos, neg, .. } | DeviceKind::Load { pos, neg, .. } => {
                vec![("pos", pos), ("neg", neg)]
            }
            DeviceKind::Series { a, b, .. } => vec![("a", a), ("b", b)],
            DeviceKind::Regulator {
                in_pos,
                in_neg,
                out_pos,
                out_neg,
                ..
            } => vec![
                ("in_pos", in_pos),
                ("in_neg", in_neg),
                ("out_pos", out_pos),
                ("out_neg", out_neg),
            ],
        }
    }

    fn terminals_mut(&mut self) -> Vec<&mut Pins> {
        match self {
            DeviceKind::Source { pos, neg, .. } | DeviceKind::Load { pos, neg, .. } => {
                vec![pos, neg]
            }
            DeviceKind::Series { a, b, .. } => vec![a, b],
            DeviceKind::Regulator {
                in_pos,
                in_neg,
                out_pos,
                out_neg,
                ..
            } => vec![in_pos, in_neg, out_pos, out_neg],
        }
    }

    /// Every number with its stored key and allowed range.
    fn values(&self) -> Vec<(&'static str, Option<i64>, std::ops::RangeInclusive<i64>)> {
        const ANY: std::ops::RangeInclusive<i64> = -MAX_VALUE..=MAX_VALUE;
        const NOT_NEGATIVE: std::ops::RangeInclusive<i64> = 0..=MAX_VALUE;
        match self {
            DeviceKind::Source {
                v_uv, r_out_uohm, ..
            } => vec![
                ("v_uv", *v_uv, ANY),
                ("r_out_uohm", *r_out_uohm, NOT_NEGATIVE),
            ],
            DeviceKind::Regulator {
                v_out_uv,
                r_out_uohm,
                input,
                ..
            } => vec![
                ("v_out_uv", *v_out_uv, ANY),
                ("r_out_uohm", *r_out_uohm, NOT_NEGATIVE),
                match input {
                    RegulatorInput::Efficiency { ppm } => {
                        ("input.efficiency_ppm", *ppm, 1..=1_000_000)
                    }
                    RegulatorInput::Bias { na } => ("input.bias_na", *na, NOT_NEGATIVE),
                },
            ],
            DeviceKind::Load { current, .. } => match current {
                LoadCurrent::Total(ua) => vec![("current_ua", *ua, NOT_NEGATIVE)],
                LoadCurrent::PerPin(pins) => pins
                    .iter()
                    .map(|(_, ua)| ("pin_currents_ua", *ua, NOT_NEGATIVE))
                    .collect(),
            },
            DeviceKind::Series {
                r_uohm, v_drop_uv, ..
            } => vec![
                ("r_uohm", *r_uohm, NOT_NEGATIVE),
                ("v_drop_uv", *v_drop_uv, ANY),
            ],
        }
    }

    /// Keys of the values the user has not given yet, each once.
    pub fn missing_values(&self) -> Vec<&'static str> {
        let mut keys: Vec<&'static str> = self
            .values()
            .into_iter()
            .filter(|(_, v, _)| v.is_none())
            .map(|(key, _, _)| key)
            .collect();
        keys.dedup();
        keys
    }
}

/// Largest magnitude of a value: every integer up to it is exact as `f64`.
pub(crate) const MAX_VALUE: i64 = 1 << 53;

impl PowerNetwork {
    /// A document without nets and devices; the limits are the estimates.
    pub fn new(ids: &mut dyn IdSource) -> PowerNetwork {
        PowerNetwork {
            id: our_id::mint(IdKind::PowerNetwork, ids),
            board: None,
            limits: Limits::default(),
            copper: Copper::default(),
            detail: Detail::default(),
            nets: Vec::new(),
            devices: Vec::new(),
            ignored: Vec::new(),
            impedance: Vec::new(),
        }
    }

    /// Adds a net and returns its ID; a net that is there already takes the new role and keeps its ID.
    pub fn set_net(&mut self, net: &str, role: NetRole, ids: &mut dyn IdSource) -> OurId {
        if let Some(known) = self.nets.iter_mut().find(|n| n.net == net) {
            known.role = role;
            let id = known.id;
            self.release_impedance_nets();
            return id;
        }
        let id = our_id::mint(IdKind::PowerRail, ids);
        self.nets.push(PowerNet {
            id,
            net: net.to_string(),
            role,
        });
        id
    }

    /// Adds a device and returns its ID.
    pub fn add_device(
        &mut self,
        component: ComponentRef,
        kind: DeviceKind,
        ids: &mut dyn IdSource,
    ) -> OurId {
        let id = our_id::mint(IdKind::PowerDevice, ids);
        self.devices.push(PowerDevice {
            id,
            component,
            kind,
            max_current_ua: None,
        });
        id
    }

    /// The net with this ID.
    pub fn net(&self, id: OurId) -> Option<&PowerNet> {
        self.nets.iter().find(|n| n.id == id)
    }

    /// Puts the lists into file order: nets and devices by ID, pins in pin order,
    /// ignored components by designator. The meaning stays the same.
    pub fn normalize(&mut self) {
        self.normalize_impedance();
        self.nets.sort_by_key(|n| n.id);
        self.devices.sort_by_key(|d| d.id);
        self.ignored
            .sort_by(|a, b| (&a.designator, &a.source_key).cmp(&(&b.designator, &b.source_key)));
        for d in &mut self.devices {
            if let DeviceKind::Load {
                current: LoadCurrent::PerPin(pins),
                ..
            } = &mut d.kind
            {
                pins.sort_by(|a, b| pin_order(&a.0, &b.0));
            }
            for t in d.kind.terminals_mut() {
                t.pins.sort_by(|a, b| pin_order(a, b));
            }
        }
    }

    /// Checks what every document must hold: IDs of the right kind and only once, known nets, no net or pin twice,
    /// values in range. Values not given are fine here. Returns the first problem.
    pub fn validate(&self) -> Result<(), SettingsError> {
        use ErrorKind::{Duplicate, Reference, Value};
        let fault = |kind, field: &str, message: &str| SettingsError::new(kind, field, message);
        let kind_of = |id: OurId, kind: IdKind, field: &str| {
            our_id::parse_kind(&id.to_string(), kind)
                .map(|_| ())
                .map_err(|e| fault(Value, field, &format!("the ID {e}")))
        };
        kind_of(self.id, IdKind::PowerNetwork, "id")?;
        for (about, limit) in self.limits.entries() {
            let max = if about.key == DROP.key {
                1_000_000
            } else {
                MAX_VALUE
            };
            let state = if limit.is_estimate() {
                "estimate"
            } else {
                "value"
            };
            let field = format!("limits.{}.{state}", about.key);
            in_range(limit.value(), &(1..=max), &field)?;
        }

        if let Some(board) = &self.board {
            not_empty(board, "board")?;
        }
        let Copper {
            temperature_mc,
            plating_nm,
        } = self.copper;
        in_range(
            temperature_mc,
            &(-100_000..=300_000),
            "copper.temperature_mc",
        )?;
        in_range(plating_nm, &(1..=1_000_000), "copper.plating_nm")?;

        let mut roles: BTreeMap<OurId, NetRole> = BTreeMap::new();
        let mut names = BTreeSet::new();
        for (i, n) in self.nets.iter().enumerate() {
            let at = format!("nets[{i}]");
            kind_of(n.id, IdKind::PowerRail, &format!("{at}.id"))?;
            if roles.insert(n.id, n.role).is_some() {
                return Err(fault(
                    Duplicate,
                    &format!("{at}.id"),
                    "the ID is used twice",
                ));
            }
            not_empty(&n.net, &format!("{at}.net"))?;
            if !names.insert(&n.net) {
                let text = format!("the net \"{}\" is listed twice", n.net);
                return Err(fault(Duplicate, &format!("{at}.net"), &text));
            }
        }

        let mut device_ids = BTreeSet::new();
        for (i, d) in self.devices.iter().enumerate() {
            let at = format!("devices[{i}]");
            kind_of(d.id, IdKind::PowerDevice, &format!("{at}.id"))?;
            if !device_ids.insert(d.id) {
                return Err(fault(
                    Duplicate,
                    &format!("{at}.id"),
                    "the ID is used twice",
                ));
            }
            not_empty(
                &d.component.designator,
                &format!("{at}.component.designator"),
            )?;
            for (key, value, range) in d.kind.values() {
                in_range(value, &range, &format!("{at}.{key}"))?;
            }
            let most = format!("{at}.max_current_ua");
            in_range(d.max_current_ua, &(0..=MAX_VALUE), &most)?;
            if d.max_current_ua.is_some() && !d.kind.delivers() {
                let text = "only a source or a regulator delivers current";
                return Err(fault(Value, &most, text));
            }
            let mut net_of_pin: BTreeMap<&str, OurId> = BTreeMap::new();
            for (key, t) in d.kind.terminals() {
                let net = format!("{at}.{key}.net");
                match roles.get(&t.net) {
                    None => {
                        return Err(fault(Reference, &net, "no net of the document has this ID"))
                    }
                    Some(NetRole::NotPower) => {
                        return Err(fault(Value, &net, "the net is marked as not a power net"))
                    }
                    Some(_) => {}
                }
                let field = format!("{at}.{key}.pins");
                if t.pins.is_empty() {
                    return Err(fault(Value, &field, "at least one pin is needed"));
                }
                let mut seen = BTreeSet::new();
                for pin in &t.pins {
                    not_empty(pin, &field)?;
                    if !seen.insert(pin) {
                        let text = format!("the pin \"{pin}\" is listed twice");
                        return Err(fault(Duplicate, &field, &text));
                    }
                    // one return pin may serve the input and the output of a regulator, but a pin is on one net
                    if *net_of_pin.entry(pin).or_insert(t.net) != t.net {
                        let text = format!("the pin \"{pin}\" is on two nets");
                        return Err(fault(Value, &field, &text));
                    }
                }
            }
            if let DeviceKind::Load {
                current: LoadCurrent::PerPin(currents),
                pos,
                ..
            } = &d.kind
            {
                let mut given: Vec<&String> = currents.iter().map(|(p, _)| p).collect();
                let mut pins: Vec<&String> = pos.pins.iter().collect();
                given.sort();
                pins.sort();
                if given != pins {
                    return Err(fault(
                        Value,
                        &format!("{at}.pin_currents_ua"),
                        "exactly the pins of \"pos\" are needed, each once",
                    ));
                }
            }
        }

        let mut ignored = BTreeSet::new();
        for (i, c) in self.ignored.iter().enumerate() {
            let field = format!("ignored[{i}].designator");
            not_empty(&c.designator, &field)?;
            if !ignored.insert((&c.designator, &c.source_key)) {
                let text = format!("the component \"{}\" is listed twice", c.designator);
                return Err(fault(Duplicate, &field, &text));
            }
        }
        self.validate_impedance()
    }
}

pub(crate) fn not_empty(text: &str, field: &str) -> Result<(), SettingsError> {
    if text.is_empty() {
        return Err(SettingsError::new(
            ErrorKind::Value,
            field,
            "the text is empty",
        ));
    }
    Ok(())
}

pub(crate) fn in_range(
    value: Option<i64>,
    range: &std::ops::RangeInclusive<i64>,
    field: &str,
) -> Result<(), SettingsError> {
    match value {
        Some(v) if !range.contains(&v) => Err(SettingsError::new(
            ErrorKind::Value,
            field,
            format!("{v} is outside {} to {}", range.start(), range.end()),
        )),
        _ => Ok(()),
    }
}
