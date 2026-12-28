//! The change `power_set_setup` asks for, made on a copy of the setup: either the whole call fits the setup and the
//! design, or the caller gets the reason and the setup stays as it is.

use std::collections::BTreeSet;

use serde_json::{Map, Value};
use tr_conn::{CompiledComponent, Netlist};
use tr_model::our_id::{IdSource, OurId};
use tr_pdn_tree::edit::{component_ref, ignore, unignore};
use tr_pdn_tree::settings::{
    ComponentRef, Detail, DeviceKind, Limit, Limits, LoadCurrent, NetRole, Pins, PowerDevice,
    PowerNetwork, RegulatorInput,
};

use super::{net_name, MICRO, MILLI, NANO, PERCENT};
use crate::session::ToolError;

pub(super) type Object = Map<String, Value>;
pub(super) type Outcome<T> = Result<T, ToolError>;

/// Terminal keys of the call; every kind of device has some of them.
const TERMINALS: [&str; 8] = [
    "pos", "neg", "in_pos", "in_neg", "out_pos", "out_neg", "a", "b",
];

pub(super) fn invalid(message: impl Into<String>) -> ToolError {
    ToolError::new("invalid", message)
}

/// The setup after the change `args` describes. Only what the call names is different from `base`.
pub fn changed(
    base: &PowerNetwork,
    netlist: &Netlist,
    args: &Value,
    ids: &mut dyn IdSource,
) -> Outcome<PowerNetwork> {
    let rails = objects(args, "rails");
    let devices = objects(args, "devices");
    known_names(base, netlist, args)?;

    let mut doc = base.clone();
    let mut named = BTreeSet::new();
    let mut dropped = Vec::new();
    for rail in &rails {
        let net = text(rail, "net");
        if !named.insert(net) {
            return Err(invalid(format!("rails: the net {net} is named twice")));
        }
        match role(text(rail, "role")) {
            Some(role) => {
                doc.set_net(net, role, ids);
            }
            None => dropped.push(net),
        }
    }
    let mut touched = BTreeSet::new();
    for device in &devices {
        change_device(&mut doc, netlist, device, &mut touched, ids)?;
    }
    for part in names(args, "ignore") {
        if let Some(c) = component(netlist, part) {
            ignore(&mut doc, netlist, &component_ref(c));
        }
    }
    for part in names(args, "unignore") {
        // the setup may still name the component as before a renumbering
        doc.ignored.retain(|c| c.designator != part);
        if let Some(c) = component(netlist, part) {
            unignore(&mut doc, netlist, &component_ref(c));
        }
    }
    for d in &doc.devices {
        for (_, terminal) in d.kind.terminals() {
            let net = doc.net(terminal.net);
            let gone = net
                .is_none_or(|n| n.role == NetRole::NotPower || dropped.contains(&n.net.as_str()));
            if gone {
                return Err(invalid(format!(
                    "The net {} is used by {} – remove or change that device in the same call",
                    net_name(&doc, terminal.net),
                    device_name(d)
                )));
            }
        }
    }
    doc.nets.retain(|n| !dropped.contains(&n.net.as_str()));
    doc.release_impedance_nets();
    if let Some(limits) = args.get("limits").and_then(Value::as_object) {
        change_limits(&mut doc.limits, limits)?;
    }
    if let Some(copper) = args.get("copper").and_then(Value::as_object) {
        for (key, slot) in [
            ("temperature_c", &mut doc.copper.temperature_mc),
            ("plating_um", &mut doc.copper.plating_nm),
        ] {
            if let Some(v) = copper.get(key) {
                *slot = stored(v, MILLI).map_err(|why| invalid(format!("copper: {key} {why}")))?;
            }
        }
    }
    let detail = args.get("detail").and_then(Value::as_str);
    if let Some(detail) = Detail::ALL.into_iter().find(|d| Some(d.as_str()) == detail) {
        doc.detail = detail;
    }
    doc.validate()
        .map_err(|e| invalid(format!("The setup would not be valid: {e}")))?;
    Ok(doc)
}

/// `U1 (load)`.
fn device_name(d: &PowerDevice) -> String {
    format!("{} ({})", d.component.designator, d.kind.as_str())
}

pub(super) fn objects<'a>(args: &'a Value, key: &str) -> Vec<&'a Object> {
    args.get(key)
        .and_then(Value::as_array)
        .map(|list| list.iter().filter_map(Value::as_object).collect())
        .unwrap_or_default()
}

fn names<'a>(args: &'a Value, key: &str) -> Vec<&'a str> {
    let list = args.get(key).and_then(Value::as_array);
    list.map(|l| l.iter().filter_map(Value::as_str).collect())
        .unwrap_or_default()
}

pub(super) fn text<'a>(o: &'a Object, key: &str) -> &'a str {
    o.get(key).and_then(Value::as_str).unwrap_or_default()
}

/// The role of a rail; `None` = undecided, the net leaves the setup.
fn role(word: &str) -> Option<NetRole> {
    match word {
        "supply" => Some(NetRole::Supply),
        "ground" => Some(NetRole::Ground),
        "not_power" => Some(NetRole::NotPower),
        _ => None,
    }
}

/// Refuses the call with every net and component the design does not have, so one answer is enough to correct it.
fn known_names(base: &PowerNetwork, netlist: &Netlist, args: &Value) -> Outcome<()> {
    let nets: BTreeSet<&str> = netlist.nets.iter().map(|n| n.name.as_str()).collect();
    let mut unknown_nets = BTreeSet::new();
    for rail in objects(args, "rails") {
        let net = text(rail, "net");
        // a net that left the design can still be taken out of the setup
        let in_setup = role(text(rail, "role")).is_none() && base.nets.iter().any(|n| n.net == net);
        if !nets.contains(net) && !in_setup {
            unknown_nets.insert(net);
        }
    }
    let mut unknown_parts: BTreeSet<&str> = names(args, "ignore")
        .into_iter()
        .filter(|part| component(netlist, part).is_none())
        .collect();
    unknown_parts.extend(names(args, "unignore").into_iter().filter(|part| {
        component(netlist, part).is_none() && !base.ignored.iter().any(|c| c.designator == *part)
    }));
    for device in objects(args, "devices") {
        for key in TERMINALS {
            if let Some(terminal) = device.get(key).and_then(Value::as_object) {
                let net = text(terminal, "net");
                if !nets.contains(net) {
                    unknown_nets.insert(net);
                }
            }
        }
        if device.contains_key("designator") {
            let designator = text(device, "designator");
            if component(netlist, designator).is_none() {
                unknown_parts.insert(designator);
            }
        }
    }
    if unknown_nets.is_empty() && unknown_parts.is_empty() {
        return Ok(());
    }
    let mut parts = Vec::new();
    for (what, names) in [("net", &unknown_nets), ("component", &unknown_parts)] {
        if !names.is_empty() {
            let names: Vec<&str> = names.iter().copied().collect();
            parts.push(format!("The design has no {what} {}", names.join(", ")));
        }
    }
    let error = ToolError::new(
        "not_found",
        format!("{} – nothing was changed", parts.join("; ")),
    );
    let close: Vec<&str> = nets
        .iter()
        .copied()
        .filter(|n| unknown_nets.iter().any(|u| u.eq_ignore_ascii_case(n)))
        .collect();
    Err(if close.is_empty() {
        error.hint("list_nets and list_parts list the names; upper and lower case matter")
    } else {
        error.hint(format!("did you mean {}?", close.join(", ")))
    })
}

pub(super) fn component<'n>(
    netlist: &'n Netlist,
    designator: &str,
) -> Option<&'n CompiledComponent> {
    netlist
        .components
        .iter()
        .find(|c| c.designator == designator)
}

fn change_device(
    doc: &mut PowerNetwork,
    netlist: &Netlist,
    o: &Object,
    touched: &mut BTreeSet<OurId>,
    ids: &mut dyn IdSource,
) -> Outcome<()> {
    let old = match o.get("id").and_then(Value::as_str) {
        Some(id) => Some(
            doc.devices
                .iter()
                .position(|d| d.id.to_string() == id)
                .ok_or_else(|| {
                    ToolError::new("not_found", format!("The setup has no device with id {id}"))
                        .hint("power_get_setup lists the devices with their ids")
                })?,
        ),
        None => None,
    };
    if let Some(i) = old {
        if !touched.insert(doc.devices[i].id) {
            return Err(invalid(format!(
                "devices: {} is named twice",
                device_name(&doc.devices[i])
            )));
        }
    }
    if o.get("remove").and_then(Value::as_bool) == Some(true) {
        let i = old.ok_or_else(|| invalid("devices: remove needs the id of the device"))?;
        if let Some(extra) = o.keys().find(|k| !matches!(k.as_str(), "id" | "remove")) {
            return Err(invalid(format!(
                "devices: {extra} has no meaning together with remove"
            )));
        }
        doc.devices.remove(i);
        return Ok(());
    }

    let mut reference = match old {
        Some(i) => doc.devices[i].component.clone(),
        None => ComponentRef {
            designator: String::new(),
            source_key: None,
        },
    };
    if o.contains_key("designator") {
        let designator = text(o, "designator");
        if let Some(c) = component(netlist, designator) {
            reference = component_ref(c);
        }
    } else if old.is_none() {
        return Err(invalid("devices: a new device needs its designator"));
    }
    let word = match (o.get("kind").and_then(Value::as_str), old) {
        (Some(word), _) => word.to_string(),
        (None, Some(i)) => doc.devices[i].kind.as_str().to_string(),
        (None, None) => {
            return Err(invalid(format!(
                "devices: {} is new and needs its kind",
                reference.designator
            )))
        }
    };
    // values and terminals stay only while the device keeps its kind
    let kept = old
        .map(|i| &doc.devices[i].kind)
        .filter(|kind| kind.as_str() == word)
        .cloned();
    let call = DeviceCall {
        o,
        doc,
        netlist,
        designator: &reference.designator,
        moved: old.is_some_and(|i| doc.devices[i].component.designator != reference.designator),
    };
    let kind = call.kind(&word, kept.as_ref())?;
    let own = old.map(|i| doc.devices[i].id);
    if let Some(twin) = doc
        .devices
        .iter()
        .filter(|d| Some(d.id) != own && d.component.designator == reference.designator)
        .find(|d| same_place(&d.kind, &kind))
    {
        return Err(
            invalid(format!("{} is on these nets already", device_name(twin)))
                .hint(format!("give its id to change it: {}", twin.id)),
        );
    }
    let known = old.and_then(|i| doc.devices[i].max_current_ua);
    let most = call.value("max_current_a", MICRO, known.filter(|_| kind.delivers()))?;
    // a component that is a device is not left out any more
    unignore(doc, netlist, &reference);
    let id = match old {
        Some(i) => {
            doc.devices[i].component = reference;
            doc.devices[i].kind = kind;
            doc.devices[i].id
        }
        None => doc.add_device(reference, kind, ids),
    };
    touched.insert(id);
    for d in doc.devices.iter_mut().filter(|d| d.id == id) {
        d.max_current_ua = most;
    }
    Ok(())
}

/// Two devices of one kind on the same nets.
fn same_place(a: &DeviceKind, b: &DeviceKind) -> bool {
    let nets = |k: &DeviceKind| -> Vec<OurId> { k.terminals().iter().map(|t| t.1.net).collect() };
    a.as_str() == b.as_str() && nets(a) == nets(b)
}

/// One entry of `devices` with what it is checked against.
struct DeviceCall<'a> {
    o: &'a Object,
    doc: &'a PowerNetwork,
    netlist: &'a Netlist,
    designator: &'a str,
    /// The device stood for another component before.
    moved: bool,
}

impl DeviceCall<'_> {
    fn error(&self, message: impl std::fmt::Display) -> ToolError {
        invalid(format!("{}: {message}", self.designator))
    }

    /// The device of kind `word`; what the call does not name comes from `old`.
    fn kind(&self, word: &str, old: Option<&DeviceKind>) -> Outcome<DeviceKind> {
        let fields: &[&str] = match word {
            "source" => &[
                "pos",
                "neg",
                "voltage_v",
                "output_resistance_ohm",
                "max_current_a",
            ],
            "regulator" => &[
                "in_pos",
                "in_neg",
                "out_pos",
                "out_neg",
                "voltage_v",
                "output_resistance_ohm",
                "max_current_a",
                "efficiency_percent",
                "bias_current_a",
            ],
            "load" => &["pos", "neg", "current_a", "pin_currents"],
            _ => &["a", "b", "resistance_ohm", "drop_v"],
        };
        let common = ["id", "designator", "kind", "remove"];
        if let Some(extra) = self
            .o
            .keys()
            .find(|k| !common.contains(&k.as_str()) && !fields.contains(&k.as_str()))
        {
            return Err(self.error(format!(
                "{extra} does not belong to a {word} – a {word} has {}",
                fields.join(", ")
            )));
        }
        let pins = |key: &str| self.terminal(key, old);
        Ok(match word {
            "source" => {
                let (v, r) = match old {
                    Some(DeviceKind::Source {
                        v_uv, r_out_uohm, ..
                    }) => (*v_uv, *r_out_uohm),
                    _ => (None, None),
                };
                DeviceKind::Source {
                    v_uv: self.value("voltage_v", MICRO, v)?,
                    r_out_uohm: self.value("output_resistance_ohm", MICRO, r)?,
                    pos: pins("pos")?,
                    neg: pins("neg")?,
                }
            }
            "regulator" => {
                let (v, r, input) = match old {
                    Some(DeviceKind::Regulator {
                        v_out_uv,
                        r_out_uohm,
                        input,
                        ..
                    }) => (*v_out_uv, *r_out_uohm, *input),
                    _ => (None, None, RegulatorInput::Efficiency { ppm: None }),
                };
                DeviceKind::Regulator {
                    v_out_uv: self.value("voltage_v", MICRO, v)?,
                    r_out_uohm: self.value("output_resistance_ohm", MICRO, r)?,
                    input: self.regulator_input(input)?,
                    in_pos: pins("in_pos")?,
                    in_neg: pins("in_neg")?,
                    out_pos: pins("out_pos")?,
                    out_neg: pins("out_neg")?,
                }
            }
            "load" => {
                let pos = pins("pos")?;
                let kept = match old {
                    Some(DeviceKind::Load { current, .. }) => current.clone(),
                    _ => LoadCurrent::Total(None),
                };
                DeviceKind::Load {
                    current: self.load_current(kept, &pos)?,
                    pos,
                    neg: pins("neg")?,
                }
            }
            _ => {
                let (r, v) = match old {
                    Some(DeviceKind::Series {
                        r_uohm, v_drop_uv, ..
                    }) => (*r_uohm, *v_drop_uv),
                    _ => (None, None),
                };
                DeviceKind::Series {
                    r_uohm: self.value("resistance_ohm", MICRO, r)?,
                    v_drop_uv: self.value("drop_v", MICRO, v)?,
                    a: pins("a")?,
                    b: pins("b")?,
                }
            }
        })
    }

    /// A value of the call in the stored unit; `null` = not given, a value the call does not name stays.
    fn value(&self, key: &str, unit: f64, old: Option<i64>) -> Outcome<Option<i64>> {
        match self.o.get(key) {
            None => Ok(old),
            Some(v) => stored(v, unit).map_err(|why| self.error(format!("{key} {why}"))),
        }
    }

    fn regulator_input(&self, old: RegulatorInput) -> Outcome<RegulatorInput> {
        let (own_ppm, own_na) = match old {
            RegulatorInput::Efficiency { ppm } => (ppm, None),
            RegulatorInput::Bias { na } => (None, na),
        };
        match (
            self.o.contains_key("efficiency_percent"),
            self.o.contains_key("bias_current_a"),
        ) {
            (true, true) => Err(self
                .error("give efficiency_percent (switching) or bias_current_a (linear), not both")),
            (true, false) => Ok(RegulatorInput::Efficiency {
                ppm: self.value("efficiency_percent", PERCENT, own_ppm)?,
            }),
            (false, true) => Ok(RegulatorInput::Bias {
                na: self.value("bias_current_a", NANO, own_na)?,
            }),
            (false, false) => Ok(old),
        }
    }

    fn load_current(&self, old: LoadCurrent, pos: &Pins) -> Outcome<LoadCurrent> {
        let Some(list) = self.o.get("pin_currents").and_then(Value::as_array) else {
            return match (self.o.contains_key("current_a"), old) {
                (true, _) => Ok(LoadCurrent::Total(self.value("current_a", MICRO, None)?)),
                (false, LoadCurrent::PerPin(old)) => {
                    let known = |pin: &String| old.iter().find(|(p, _)| p == pin).and_then(|c| c.1);
                    let pins = pos.pins.iter().map(|p| (p.clone(), known(p)));
                    Ok(LoadCurrent::PerPin(pins.collect()))
                }
                (false, total) => Ok(total),
            };
        };
        if self.o.contains_key("current_a") {
            return Err(
                self.error("give current_a (the whole load) or pin_currents (per pin), not both")
            );
        }
        let mut currents: Vec<(String, Option<i64>)> = pos
            .pins
            .iter()
            .map(|pin| {
                let known = match &old {
                    LoadCurrent::PerPin(old) => {
                        old.iter().find(|(p, _)| p == pin).and_then(|c| c.1)
                    }
                    LoadCurrent::Total(_) => None,
                };
                (pin.clone(), known)
            })
            .collect();
        let mut named = BTreeSet::new();
        for entry in list.iter().filter_map(Value::as_object) {
            let pin = text(entry, "pin");
            if !named.insert(pin) {
                return Err(self.error(format!("pin_currents names the pin {pin} twice")));
            }
            let slot = currents.iter_mut().find(|(p, _)| p == pin).ok_or_else(|| {
                self.error(format!(
                    "pin_currents: the pin {pin} is not a supply pin of the load"
                ))
            })?;
            let given = entry.get("current_a").unwrap_or(&Value::Null);
            slot.1 = stored(given, MICRO)
                .map_err(|why| self.error(format!("current_a of the pin {pin} {why}")))?;
        }
        Ok(LoadCurrent::PerPin(currents))
    }

    /// The pins of one terminal: as the call names them, all pins of the component on the net when it names only the
    /// net, or as they were.
    fn terminal(&self, key: &str, old: Option<&DeviceKind>) -> Outcome<Pins> {
        let given = self.o.get(key).and_then(Value::as_object);
        let Some(given) = given else {
            let kept = old.and_then(|k| k.terminals().into_iter().find(|t| t.0 == key));
            return match kept {
                // pins of another component say nothing about this one
                Some((_, pins)) if !self.moved => Ok(pins.clone()),
                Some((_, pins)) => self.pins_on(key, &net_name(self.doc, pins.net), None),
                None => Err(self.error(format!("{key} is missing: {{\"net\": …}}"))),
            };
        };
        let pins = given.get("pins").and_then(Value::as_array).map(|list| {
            list.iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect()
        });
        self.pins_on(key, text(given, "net"), pins)
    }

    fn pins_on(&self, key: &str, net: &str, wanted: Option<Vec<String>>) -> Outcome<Pins> {
        let rail = self.doc.nets.iter().find(|n| n.net == net);
        let Some(rail) = rail else {
            return Err(self
                .error(format!("{key}: the net {net} is not in the setup"))
                .hint("name it in rails of the same call as supply or ground"));
        };
        let part = component(self.netlist, self.designator).ok_or_else(|| {
            ToolError::new(
                "not_found",
                format!("The design has no component {}", self.designator),
            )
        })?;
        let on_net = |net_of_pin: &Option<String>| net_of_pin.as_deref() == Some(net);
        let pins = match wanted {
            None => {
                let mut all: Vec<String> = Vec::new();
                for (pin, at) in &part.pins {
                    if on_net(at) && !all.contains(pin) {
                        all.push(pin.clone());
                    }
                }
                if all.is_empty() {
                    return Err(ToolError::new(
                        "not_found",
                        format!("{} has no pin on the net {net} ({key})", self.designator),
                    ));
                }
                all
            }
            Some(pins) => {
                for pin in &pins {
                    let mut places = part.pins.iter().filter(|(p, _)| p == pin).peekable();
                    if places.peek().is_none() {
                        let message = format!("{} has no pin {pin} ({key})", self.designator);
                        return Err(ToolError::new("not_found", message));
                    }
                    let elsewhere: Vec<&str> = places
                        .filter(|(_, at)| !on_net(at))
                        .map(|(_, at)| at.as_deref().unwrap_or("no net"))
                        .collect();
                    if let Some(at) = elsewhere.first() {
                        return Err(self.error(format!(
                            "{key}: the pin {pin} is on {at}, not on the net {net}"
                        )));
                    }
                }
                pins
            }
        };
        Ok(Pins { net: rail.id, pins })
    }
}

/// A number of the call in steps of the stored unit (`per_unit` steps make 1). A number is never turned into 0
/// or cut off silently.
pub(super) fn stored(v: &Value, per_unit: f64) -> Result<Option<i64>, String> {
    /// Every integer up to this size is exact as `f64`; the settings file has the same bound.
    const MAX: f64 = 9_007_199_254_740_992.0;
    if v.is_null() {
        return Ok(None);
    }
    let number = v
        .as_f64()
        .ok_or_else(|| format!("must be a number or null, not {v}"))?;
    let steps = (number * per_unit).round();
    if !steps.is_finite() || steps.abs() > MAX {
        return Err(format!("{number} is too large"));
    }
    if steps == 0.0 && number != 0.0 {
        return Err(format!(
            "{number} is below the smallest step {}",
            1.0 / per_unit
        ));
    }
    Ok(Some(steps as i64))
}

fn change_limits(limits: &mut Limits, given: &Object) -> Outcome<()> {
    let estimates = Limits::default();
    let table = [
        (
            "max_drop_percent",
            PERCENT,
            &mut limits.max_drop_ppm,
            estimates.max_drop_ppm,
        ),
        (
            "max_current_density_a_per_mm2",
            MICRO,
            &mut limits.max_current_density,
            estimates.max_current_density,
        ),
        (
            "max_hole_current_a",
            MICRO,
            &mut limits.max_barrel_current_ua,
            estimates.max_barrel_current_ua,
        ),
    ];
    for (key, unit, limit, estimate) in table {
        let Some(v) = given.get(key) else { continue };
        *limit = match v.as_str() {
            Some("off") => Limit::Off,
            Some("estimate") => estimate,
            Some("confirm") if *limit == Limit::Off => {
                return Err(invalid(format!(
                    "limits: {key} is off, there is no number to confirm"
                )))
            }
            Some("confirm") => limit.confirmed(),
            _ => match stored(v, unit) {
                Ok(Some(n)) if n > 0 => Limit::Set(n),
                Ok(_) => {
                    return Err(invalid(format!(
                    "limits: {key} must be a number above 0, \"confirm\", \"estimate\" or \"off\""
                )))
                }
                Err(why) => return Err(invalid(format!("limits: {key} {why}"))),
            },
        };
    }
    Ok(())
}
