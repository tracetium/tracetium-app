//! The power network analysis for an assistant (docs/pdn-ui.md, section 4): `power_get_setup` and `power_set_setup`,
//! and the impedance of a rail ([`impedance`]). The setup lives in one place, the same one the Power Network panel
//! edits; nothing is kept here.

mod change;
mod impedance;
mod impedance_change;
mod impedance_tools;
#[cfg(test)]
mod tests;

use serde_json::{json, Map, Value};
use tr_conn::natural;
use tr_model::our_id::{OsIds, OurId};
use tr_pdn_tree::propose::{Confidence, NetProposal, Reason, Role};
use tr_pdn_tree::settings::{
    DeviceKind, Limit, Limits, LoadCurrent, NetRole, Pins, PowerDevice, PowerNet, PowerNetwork,
    RegulatorInput, ASSUMED_TEMPERATURE_MC,
};
use tr_ui::pdn::setup::{boards, is_setup_path};
use tr_ui::pdn::view::View;
use tr_ui::TracetiumApp;

use crate::session::{board_doc, failed, no_project, ok, paged, ToolError, ToolResult};

/// Name of the undo step `power_set_setup` makes.
const STEP: &str = "Power Analysis Setup";

/// Stored steps of one volt, ampere, ohm and of one A/mm² (stored in A/m²).
const MICRO: f64 = 1e6;
/// Stored steps of one ampere where nA are stored.
const NANO: f64 = 1e9;
/// Stored steps of one percent (stored in ppm).
const PERCENT: f64 = 1e4;
/// Stored steps of one °C (stored in thousandths) and of one µm (stored in nm).
const MILLI: f64 = 1e3;

pub(crate) use impedance::{finish, running, start, Job};
pub(crate) use impedance_tools::tools as impedance_tools;

/// The setup tools session.rs hands to [`call`] (one shared dispatch arm, G23 ceiling of session.rs).
pub fn handles(name: &str) -> bool {
    matches!(
        name,
        "power_get_setup" | "power_set_setup" | "power_get_impedance" | "power_set_impedance"
    ) || calculates(name)
}

/// The tools that wait for the worker thread.
pub fn calculates(name: &str) -> bool {
    matches!(name, "power_run_impedance" | "power_propose_capacitors")
}

/// Runs the setup tool `name` (one of [`handles`]).
pub fn call(app: &mut TracetiumApp, name: &str, args: &Value) -> ToolResult {
    let p = app.project.as_ref().ok_or_else(no_project)?;
    let board = board_doc(p, args)?;
    match name {
        "power_set_setup" => set_setup(app, &board, args),
        "power_get_setup" => get_setup(app, &board, args),
        "power_set_impedance" => impedance_change::set(app, &board, args),
        "power_get_impedance" => impedance::get(app, &board, args),
        _ => impedance::run(app, name, args),
    }
}

/// The setup as the panel sees it: the same blockers, notes, voltages and currents. A board without a setup has an
/// empty one, which is kept nowhere.
fn view(app: &mut TracetiumApp, board: &str) -> Result<View, ToolError> {
    let basis = app.power_basis(board).map_err(failed)?;
    let known = app.power_setup(board).map_err(failed)?.cloned();
    let doc = known.unwrap_or_else(|| PowerNetwork::new(&mut OsIds));
    Ok(View::new(board, doc, basis))
}

fn get_setup(app: &mut TracetiumApp, board: &str, args: &Value) -> ToolResult {
    let v = view(app, board)?;
    let mut data = setup_json(&v);
    let proposals = &v.basis.proposals;
    let open: Vec<Value> = proposals
        .nets
        .iter()
        .filter(|p| !v.doc.nets.iter().any(|n| n.net == p.net))
        .map(proposal_json)
        .collect();
    let (total, shown) = paged(open, args);
    let text = format!(
        "{board}: {} nets and {} devices in the setup, {total} more nets proposed, {}",
        v.doc.nets.len(),
        v.doc.devices.len(),
        match v.blockers.len() {
            0 => "nothing is missing".to_string(),
            n => format!("{n} points still open"),
        }
    );
    data.insert("proposals_total".into(), json!(total));
    data.insert("proposals".into(), shown.into());
    let warnings: Vec<&String> = v.basis.errors.iter().chain(&proposals.warnings).collect();
    data.insert("warnings".into(), json!(warnings));
    about_file(app, board, &mut data);
    ok(text, Value::Object(data))
}

fn set_setup(app: &mut TracetiumApp, board: &str, args: &Value) -> ToolResult {
    let mut refused = None;
    let mut impedance_dropped = Vec::new();
    let made = app.edit_power_setup(board, STEP, |net, basis, ids| {
        match change::changed(net, &basis.netlist, args, ids) {
            Ok(new) => {
                let gone = net.impedance.iter().map(|z| z.supply);
                let gone = gone.filter(|id| new.impedance_of(*id).is_none());
                impedance_dropped = gone.map(|id| net_name(net, id)).collect();
                *net = new;
                Ok(())
            }
            Err(e) => {
                let why = e.message.clone();
                refused = Some(e);
                Err(why)
            }
        }
    });
    let made = made.map_err(|e| refused.unwrap_or_else(|| failed(e)))?;
    let mut data = setup_json(&view(app, board)?);
    data.insert("changed".into(), json!(made));
    data.insert("undo".into(), if made { json!(STEP) } else { Value::Null });
    data.insert("impedance_dropped".into(), json!(impedance_dropped));
    about_file(app, board, &mut data);
    let text = if made {
        let lost = match impedance_dropped.is_empty() {
            true => String::new(),
            false => format!(
                "; the impedance input of {} went with it",
                impedance_dropped.join(", ")
            ),
        };
        format!("{board}: the power analysis setup was changed (one undo step: {STEP}){lost}")
    } else {
        format!("{board}: the setup was like this already – nothing was changed")
    };
    ok(text, Value::Object(data))
}

/// The board, the name of its setup for `save`, `undo` and `redo`, and whether the setup has unsaved changes. The
/// key is `board`, not `document`: the board itself is not changed.
fn about_file(app: &mut TracetiumApp, board: &str, data: &mut Map<String, Value>) {
    data.insert("board".into(), json!(board));
    let name = app.power_setup_name(board);
    data.insert("setup_document".into(), json!(name));
    let setup = app.pdn.setups.get(board);
    let unsaved = setup.is_some_and(|s| s.is_dirty());
    data.insert("unsaved".into(), json!(unsaved));
    data.insert(
        "on_disk".into(),
        json!(setup.is_some_and(|s| s.path.is_some())),
    );
}

/// The board whose setup `args.document` names (`Demo.TrPdn`), and that name; `None`: the call is about another
/// document.
fn setup_board(app: &mut TracetiumApp, args: &Value) -> Option<(String, String)> {
    let wanted = args.get("document")?.as_str()?.trim();
    if !is_setup_path(wanted) {
        return None;
    }
    let boards = boards(app.project.as_ref()?);
    boards.into_iter().find_map(|board| {
        let name = app.power_setup_name(&board);
        let there = app.pdn.setups.get(&board).is_some();
        (there && name.eq_ignore_ascii_case(wanted)).then_some((board, name))
    })
}

/// `undo` and `redo` of a setup; `None`: the call is not about one.
pub fn undo_redo(app: &mut TracetiumApp, args: &Value, undo: bool) -> Option<ToolResult> {
    let (board, name) = setup_board(app, args)?;
    let labels = |app: &TracetiumApp| {
        let setup = app.pdn.setups.get(&board);
        let label = |l: Option<&str>| l.map(str::to_string);
        (
            label(setup.and_then(|s| s.undo_label())),
            label(setup.and_then(|s| s.redo_label())),
        )
    };
    let before = labels(app);
    let (key, word) = if undo {
        ("undone", "undo")
    } else {
        ("redone", "redo")
    };
    let step = if undo { before.0 } else { before.1 };
    let Some(step) = step.filter(|_| app.undo_power_setup(&board, undo)) else {
        let message = format!("{name}: nothing to {word}");
        return Some(Err(ToolError::new("not_found", message)));
    };
    let (next_undo, next_redo) = labels(app);
    Some(ok(
        format!("{name}: {key} \"{step}\""),
        json!({"document": name, key: step, "next_undo": next_undo, "next_redo": next_redo}),
    ))
}

/// The setups with unsaved changes, by the names `save` takes. They are no documents of the project.
pub fn unsaved(app: &mut TracetiumApp) -> Vec<String> {
    let boards = app.unsaved_power_setups();
    boards.iter().map(|b| app.power_setup_name(b)).collect()
}

/// Every unsaved setup written, for `save` without a document: the names of the saved ones.
pub fn save_all(app: &mut TracetiumApp) -> Result<Vec<String>, ToolError> {
    let mut saved = Vec::new();
    for board in app.unsaved_power_setups() {
        write(app, &board)?;
        saved.push(app.power_setup_name(&board));
    }
    Ok(saved)
}

fn write(app: &mut TracetiumApp, board: &str) -> Result<(), ToolError> {
    let before = app.messages.len();
    if app.save_power_setup(board) {
        return Ok(());
    }
    let why = app.messages[before.min(app.messages.len())..].join(" | ");
    Err(failed(why))
}

/// `save` of a setup; `None`: the call is not about one.
pub fn save(app: &mut TracetiumApp, args: &Value) -> Option<ToolResult> {
    let (board, name) = setup_board(app, args)?;
    if args.get("file_name").is_some() {
        return Some(Err(ToolError::new(
            "invalid",
            "A power analysis setup has the name of its board; save it without file_name",
        )));
    }
    if let Err(e) = write(app, &board) {
        return Some(Err(e));
    }
    let mut still = app.dirty_documents();
    still.extend(unsaved(app));
    Some(ok(
        format!("Saved {name}"),
        json!({"saved": [name], "still_modified": still}),
    ))
}

/// The name of a net of the setup.
fn net_name(doc: &PowerNetwork, id: OurId) -> String {
    doc.net(id).map_or_else(|| "?".into(), |n| n.net.clone())
}

fn in_unit(v: Option<i64>, per_unit: f64) -> Value {
    v.map_or(Value::Null, |v| json!(v as f64 / per_unit))
}

/// The setup as the tools answer it.
fn setup_json(v: &View) -> Map<String, Value> {
    let doc = &v.doc;
    // the file keeps nets and devices by ID: an order by name is the same before saving and after opening
    let mut nets: Vec<&PowerNet> = doc.nets.iter().collect();
    nets.sort_by(|a, b| {
        let later = |n: &PowerNet| n.role != NetRole::Supply;
        (later(a).cmp(&later(b))).then_with(|| natural(&a.net, &b.net))
    });
    let rails: Vec<Value> = nets.into_iter().map(|n| rail_json(v, n)).collect();
    let mut parts: Vec<&PowerDevice> = doc.devices.iter().collect();
    parts.sort_by(|a, b| {
        natural(&a.component.designator, &b.component.designator).then(a.id.cmp(&b.id))
    });
    let devices: Vec<Value> = parts.into_iter().map(|d| device_json(doc, d)).collect();
    let mut ignored: Vec<&String> = doc.ignored.iter().map(|c| &c.designator).collect();
    ignored.sort_by(|a, b| natural(a, b));
    let missing: Vec<&String> = v.blockers.iter().map(|b| &b.text).collect();
    let temperature = doc.copper.temperature_mc;
    let mut m = Map::new();
    m.insert("rails".into(), rails.into());
    m.insert("devices".into(), devices.into());
    m.insert("ignored".into(), json!(ignored));
    m.insert("limits".into(), limits_json(&doc.limits));
    m.insert(
        "copper".into(),
        json!({"temperature_c": in_unit(temperature.or(Some(ASSUMED_TEMPERATURE_MC)), MILLI),
            "temperature_assumed": temperature.is_none(),
            "plating_um": in_unit(doc.copper.plating_nm, MILLI)}),
    );
    m.insert("detail".into(), json!(doc.detail.as_str()));
    let mut stated: Vec<_> = doc.impedance.iter().collect();
    stated.sort_by(|a, b| natural(&net_name(doc, a.supply), &net_name(doc, b.supply)));
    let stated = stated.into_iter().map(|z| {
        json!({"rail": net_name(doc, z.supply), "return": z.ret.map(|r| net_name(doc, r)),
            "load": z.load.as_ref().map(|c| &c.designator)})
    });
    m.insert("impedance".into(), stated.collect());
    m.insert("complete".into(), json!(missing.is_empty()));
    m.insert("missing".into(), json!(missing));
    m.insert("notes".into(), json!(v.notes));
    m
}

/// A net of the setup with what the setup alone says about it. A current of which a part is not known is `at_least`,
/// never the whole.
fn rail_json(v: &View, n: &PowerNet) -> Value {
    let mut m = Map::new();
    m.insert("net".into(), json!(n.net));
    m.insert("role".into(), json!(n.role.as_str()));
    let in_design = v.basis.netlist.nets.iter().any(|x| x.name == n.net);
    m.insert("in_design".into(), json!(in_design));
    let on_board = v.basis.board_nets.contains(&n.net);
    m.insert("on_board".into(), json!(on_board));
    if n.role == NetRole::Supply {
        let volts = v.volts.nets.get(&n.id).copied();
        m.insert("voltage_v".into(), in_unit(volts, MICRO));
        let current = v.draws.get(&n.id).map(|d| {
            let unknown: Vec<&str> = d
                .unknown
                .iter()
                .filter_map(|id| v.doc.devices.iter().find(|x| x.id == *id))
                .map(|x| x.component.designator.as_str())
                .collect();
            let key = if unknown.is_empty() {
                "total_a"
            } else {
                "at_least_a"
            };
            json!({key: in_unit(Some(d.ua), MICRO), "unknown": unknown, "shared": d.shared,
                "available_a": in_unit(d.available_ua, MICRO)})
        });
        m.insert("current".into(), current.unwrap_or(Value::Null));
    }
    Value::Object(m)
}

fn device_json(doc: &PowerNetwork, d: &PowerDevice) -> Value {
    let mut m = Map::new();
    m.insert("id".into(), json!(d.id.to_string()));
    m.insert("designator".into(), json!(d.component.designator));
    m.insert("kind".into(), json!(d.kind.as_str()));
    let pins_json = |t: &Pins| json!({"net": net_name(doc, t.net), "pins": t.pins});
    for (key, t) in d.kind.terminals() {
        m.insert(key.into(), pins_json(t));
    }
    let mut value = |key: &str, v: Option<i64>, unit: f64| {
        m.insert(key.into(), in_unit(v, unit));
    };
    match &d.kind {
        DeviceKind::Source {
            v_uv, r_out_uohm, ..
        } => {
            value("voltage_v", *v_uv, MICRO);
            value("output_resistance_ohm", *r_out_uohm, MICRO);
            value("max_current_a", d.max_current_ua, MICRO);
        }
        DeviceKind::Regulator {
            v_out_uv,
            r_out_uohm,
            input,
            ..
        } => {
            value("voltage_v", *v_out_uv, MICRO);
            value("output_resistance_ohm", *r_out_uohm, MICRO);
            value("max_current_a", d.max_current_ua, MICRO);
            match input {
                RegulatorInput::Efficiency { ppm } => value("efficiency_percent", *ppm, PERCENT),
                RegulatorInput::Bias { na } => value("bias_current_a", *na, NANO),
            }
        }
        DeviceKind::Load { current, .. } => match current {
            LoadCurrent::Total(ua) => value("current_a", *ua, MICRO),
            LoadCurrent::PerPin(pins) => {
                let list: Vec<Value> = pins
                    .iter()
                    .map(|(pin, ua)| json!({"pin": pin, "current_a": in_unit(*ua, MICRO)}))
                    .collect();
                m.insert("pin_currents".into(), list.into());
            }
        },
        DeviceKind::Series {
            r_uohm, v_drop_uv, ..
        } => {
            value("resistance_ohm", *r_uohm, MICRO);
            value("drop_v", *v_drop_uv, MICRO);
        }
    }
    Value::Object(m)
}

fn limits_json(limits: &Limits) -> Value {
    let names = [
        ("max_drop_percent", PERCENT),
        ("max_current_density_a_per_mm2", MICRO),
        ("max_hole_current_a", MICRO),
    ];
    let mut m = Map::new();
    for ((name, unit), (about, limit)) in names.into_iter().zip(limits.entries()) {
        let entry = match limit {
            Limit::Estimate(v) => json!({"value": in_unit(Some(v), unit), "state": "estimate",
                "reason": about.reason}),
            Limit::Set(v) => json!({"value": in_unit(Some(v), unit), "state": "set"}),
            Limit::Off => json!({"value": null, "state": "off"}),
        };
        m.insert(name.into(), entry);
    }
    Value::Object(m)
}

/// A proposal for a net nobody decided about yet.
fn proposal_json(p: &NetProposal) -> Value {
    let role = p.role.map(|r| match r {
        Role::Supply => "supply",
        Role::Ground => "ground",
    });
    let confidence = match p.confidence {
        Confidence::Weak => "weak",
        Confidence::Likely => "likely",
        Confidence::Strong => "strong",
    };
    let reasons: Vec<String> = p.reasons.iter().map(Reason::describe).collect();
    let name_only = p.reasons.iter().all(|r| matches!(r, Reason::Name { .. }));
    json!({"net": p.net, "role": role, "confidence": confidence, "reasons": reasons,
        "name_only": name_only})
}
