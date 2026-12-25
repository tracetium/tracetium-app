//! `power_set_impedance`: what the user states for the impedance of a rail, whole call or nothing, as one undo step of
//! the setup – the same one a field of the panel makes.

use std::collections::BTreeSet;

use serde_json::{json, Value};
use tr_conn::Netlist;
use tr_pdn_tree::edit::component_ref;
use tr_pdn_tree::impedance::{CandidatePart, CapacitorValues, ImpedanceInput, OutputModel};
use tr_pdn_tree::settings::ComponentRef;
use tr_ui::pdn::change::Change;
use tr_ui::pdn::impedance::parts_between;
use tr_ui::pdn::impedance_view::ImpedanceView;
use tr_ui::TracetiumApp;

use super::change::{component, invalid, objects, stored, text, Object, Outcome};
use super::impedance::{answer, supply, MICROFARAD, NANOHENRY};
use super::{MICRO, PERCENT};
use crate::session::{failed, ok, ToolError, ToolResult};

pub(super) fn set(app: &mut TracetiumApp, board: &str, args: &Value) -> ToolResult {
    let supply = supply(app, board, args)?;
    let basis = app.power_basis(board).map_err(failed)?;
    let shown = app.impedance_now(board, supply).map_err(failed)?;
    let new = changed(&shown, &basis.netlist, args)?;
    let change = Change::Impedance(Box::new(new.clone()));
    let step = change.what();
    // what is only shown, as the one return there is, makes no step of its own
    let made = new != shown.input
        && app
            .edit_power_setup(board, step, |doc, basis, ids| change.apply(doc, basis, ids))
            .map_err(|e| invalid(format!("The input would not be valid: {e}")))?;
    let (now, mut data) = answer(app, board, supply, args)?;
    data.insert("changed".into(), json!(made));
    data.insert("undo".into(), if made { json!(step) } else { Value::Null });
    let text = match made {
        true => format!("changed (one undo step: {step}); {now}"),
        false => format!("it was like this already, nothing was changed; {now}"),
    };
    ok(text, Value::Object(data))
}

/// The input after the call; only what it names is different.
pub(super) fn changed(
    shown: &ImpedanceView,
    netlist: &Netlist,
    args: &Value,
) -> Outcome<ImpedanceInput> {
    let mut z = shown.input.clone();
    if let Some(v) = args.get("return") {
        z.ret = match name(v, "return")? {
            None => None,
            Some(net) => {
                let ret = shown.returns.iter().find(|(_, n)| n == net);
                let ret = ret.ok_or_else(|| {
                    ToolError::new("not_found", format!("{net} is no ground of the setup"))
                        .hint("power_set_setup takes a net in with the role ground")
                })?;
                Some(ret.0)
            }
        };
    }
    let known = Known::new(shown, netlist, &z);
    if let Some(v) = args.get("load") {
        let load = name(v, "load")?.map(|d| known.part(d)).transpose()?;
        if load != z.load {
            // the pin was one of the load before
            z.load_pin = None;
        }
        z.load = load;
    }
    if let Some(v) = args.get("load_pin") {
        z.load_pin = match name(v, "load_pin")? {
            None => None,
            Some(pin) => Some(load_pin(shown, netlist, &z, pin)?),
        };
    }
    for r in objects(args, "regulators") {
        regulator(&mut z, &known, r)?;
    }
    let (d, t) = (&mut z.dielectric, &mut z.target);
    put(args.as_object(), "eps_r", MICRO, &mut d.eps_r_ppm)?;
    put(
        args.as_object(),
        "loss_tangent",
        MICRO,
        &mut d.loss_tangent_ppm,
    )?;
    let target = args.get("target").and_then(Value::as_object);
    put(target, "supply_v", MICRO, &mut t.supply_uv)?;
    put(target, "ripple_percent", PERCENT, &mut t.ripple_ppm)?;
    put(target, "step_a", MICRO, &mut t.step_ua)?;
    for (key, slot) in [("f_min_hz", &mut z.f_min_hz), ("f_max_hz", &mut z.f_max_hz)] {
        let given = args.get(key).and_then(Value::as_f64);
        if let Some(f) = given.filter(|f| f.fract() != 0.0) {
            return Err(invalid(format!("{key}: {f} is not a whole number")));
        }
        put(args.as_object(), key, 1.0, slot)?;
    }
    for c in objects(args, "capacitors") {
        capacitors(&mut z, &known, c)?;
    }
    for c in objects(args, "candidates") {
        candidate(&mut z, c)?;
    }
    one_role(&z)?;
    Ok(z)
}

/// The load or a regulator counted as a capacitor too would make the rail look better than it is.
fn one_role(z: &ImpedanceInput) -> Outcome<()> {
    let regulators = z.regulators.iter().map(|r| (&r.component, "a regulator"));
    let load = z.load.iter().map(|c| (c, "the load"));
    let mut other = load.chain(regulators);
    match other.find(|(c, _)| z.capacitors.iter().any(|x| x.component == **c)) {
        Some((c, role)) => Err(invalid(format!(
            "{} is {role} and has values as a capacitor",
            c.designator
        ))
        .hint("null in capacitors takes its values back")),
        None => Ok(()),
    }
}

/// A text or null.
fn name<'a>(v: &'a Value, key: &str) -> Outcome<Option<&'a str>> {
    match v {
        Value::Null => Ok(None),
        Value::String(s) => Ok(Some(s)),
        _ => Err(invalid(format!("{key} must be a name or null, not {v}"))),
    }
}

/// A number the call names, or null for "not given".
fn put(o: Option<&Object>, key: &str, unit: f64, slot: &mut Option<i64>) -> Outcome<()> {
    if let Some(v) = o.and_then(|o| o.get(key)) {
        *slot = stored(v, unit).map_err(|why| invalid(format!("{key} {why}")))?;
    }
    Ok(())
}

fn part_values(
    o: &Object,
    c_ff: &mut Option<i64>,
    esr_uohm: &mut Option<i64>,
    esl_fh: &mut Option<i64>,
) -> Outcome<()> {
    put(Some(o), "capacitance_uf", MICROFARAD, c_ff)?;
    put(Some(o), "esr_ohm", MICRO, esr_uohm)?;
    put(Some(o), "esl_nh", NANOHENRY, esl_fh)
}

/// The parts a call can name: those with a pin on the rail and on its return, those the board gave, and those the
/// input holds already.
struct Known<'a> {
    netlist: &'a Netlist,
    parts: Vec<ComponentRef>,
    between: Option<(String, String)>,
}

impl<'a> Known<'a> {
    fn new(shown: &ImpedanceView, netlist: &'a Netlist, z: &ImpedanceInput) -> Known<'a> {
        let net = |id| shown.net(id).to_string();
        let between = z.ret.map(|r| (net(z.supply), net(r)));
        let mut parts = match &between {
            Some((s, r)) => parts_between(netlist, s, r),
            None => Vec::new(),
        };
        let groups = shown.groups.iter().flat_map(|g| &g.parts);
        parts.extend(groups.map(|(_, c)| c.clone()));
        parts.extend(shown.maybe.iter().map(|(_, c, _)| c.clone()));
        parts.extend(z.load.iter().cloned());
        parts.extend(z.regulators.iter().map(|r| r.component.clone()));
        parts.extend(z.capacitors.iter().map(|c| c.component.clone()));
        Known {
            netlist,
            parts,
            between,
        }
    }

    fn part(&self, designator: &str) -> Outcome<ComponentRef> {
        if let Some(c) = self.parts.iter().find(|c| c.designator == designator) {
            return Ok(c.clone());
        }
        let there = component(self.netlist, designator).map(component_ref);
        Err(match (&self.between, there) {
            (_, None) => ToolError::new(
                "not_found",
                format!("The design has no component {designator}"),
            )
            .hint("list_parts lists the names; upper and lower case matter"),
            (Some((supply, ret)), Some(_)) => invalid(format!(
                "{designator} has no pins on both {supply} and {ret}"
            )),
            (None, Some(_)) => invalid("The rail has no return yet: name it as return"),
        })
    }
}

fn load_pin(
    shown: &ImpedanceView,
    netlist: &Netlist,
    z: &ImpedanceInput,
    pin: &str,
) -> Outcome<String> {
    let load = z.load.as_ref();
    let load = load.ok_or_else(|| invalid("load_pin needs the load it belongs to"))?;
    let net = shown.net(z.supply);
    let on_rail = component(netlist, &load.designator).is_some_and(|c| {
        let mut pins = c.pins.iter();
        pins.any(|(p, n)| p == pin && n.as_deref() == Some(net))
    });
    match on_rail {
        true => Ok(pin.to_string()),
        false => Err(ToolError::new(
            "not_found",
            format!("{} has no pin {pin} on {net}", load.designator),
        )),
    }
}

/// `remove` stands alone with the key of its entry.
fn removes(o: &Object, key: &str) -> Outcome<bool> {
    if o.get("remove").and_then(Value::as_bool) != Some(true) {
        return Ok(false);
    }
    match o.keys().find(|k| *k != key && *k != "remove") {
        Some(extra) => Err(invalid(format!(
            "{}: {extra} has no meaning together with remove",
            text(o, key)
        ))),
        None => Ok(true),
    }
}

fn regulator(z: &mut ImpedanceInput, known: &Known, o: &Object) -> Outcome<()> {
    let part = known.part(text(o, "designator"))?;
    let at = z.regulators.iter().position(|r| r.component == part);
    if removes(o, "designator")? {
        let at = at.ok_or_else(|| not_there(&part.designator, "regulators"))?;
        z.regulators.remove(at);
        return Ok(());
    }
    let mut new = match at {
        Some(at) => z.regulators[at].clone(),
        None => OutputModel {
            component: part,
            r_uohm: None,
            l_fh: None,
        },
    };
    put(Some(o), "output_resistance_ohm", MICRO, &mut new.r_uohm)?;
    put(Some(o), "output_inductance_nh", NANOHENRY, &mut new.l_fh)?;
    match at {
        Some(at) => z.regulators[at] = new,
        None => z.regulators.push(new),
    }
    Ok(())
}

fn not_there(name: &str, list: &str) -> ToolError {
    ToolError::new("not_found", format!("{name} is not among the {list}"))
}

/// The same values for every part of `designators`. An entry nothing is stated in any more goes.
fn capacitors(z: &mut ImpedanceInput, known: &Known, o: &Object) -> Outcome<()> {
    let names = o.get("designators").and_then(Value::as_array);
    let names: BTreeSet<&str> = names
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect();
    for name in names {
        let part = known.part(name)?;
        let at = z.capacitors.iter().position(|c| c.component == part);
        let mut new = match at {
            Some(at) => z.capacitors.remove(at),
            None => CapacitorValues {
                component: part,
                c_ff: None,
                esr_uohm: None,
                esl_fh: None,
                left_out: false,
            },
        };
        part_values(o, &mut new.c_ff, &mut new.esr_uohm, &mut new.esl_fh)?;
        if let Some(out) = o.get("left_out").and_then(Value::as_bool) {
            new.left_out = out;
        }
        let states = new.left_out
            || [new.c_ff, new.esr_uohm, new.esl_fh]
                .iter()
                .any(Option::is_some);
        if states {
            z.capacitors.insert(at.unwrap_or(z.capacitors.len()), new);
        }
    }
    Ok(())
}

fn candidate(z: &mut ImpedanceInput, o: &Object) -> Outcome<()> {
    let name = text(o, "name");
    let at = z.candidates.iter().position(|c| c.name == name);
    if removes(o, "name")? {
        let at = at.ok_or_else(|| not_there(name, "candidates"))?;
        z.candidates.remove(at);
        return Ok(());
    }
    let mut new = match at {
        Some(at) => z.candidates[at].clone(),
        None => CandidatePart {
            name: name.to_string(),
            c_ff: None,
            esr_uohm: None,
            esl_fh: None,
        },
    };
    part_values(o, &mut new.c_ff, &mut new.esr_uohm, &mut new.esl_fh)?;
    match at {
        Some(at) => z.candidates[at] = new,
        None => z.candidates.push(new),
    }
    Ok(())
}
