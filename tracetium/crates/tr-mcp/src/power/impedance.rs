//! The impedance over frequency of a rail for an assistant: `power_get_impedance` reads what the Impedance part of the
//! panel shows, `power_run_impedance` and `power_propose_capacitors` press its buttons. The numbers are those of the
//! panel's own runs; a result of other values than now is `outdated`, a missing value is named and never filled in.

use std::sync::Arc;
use std::time::Duration;

use serde_json::{json, Map, Value};
use tr_model::our_id::OurId;
use tr_pdn_ac::Extremum;
use tr_ui::pdn::impedance::{si, Answer, Swept, F_MAX_HZ, F_MIN_HZ, MODEL};
use tr_ui::pdn::impedance_view::{rail, Group, ImpedanceView};
use tr_ui::pdn::proposal::Proposal;
use tr_ui::TracetiumApp;

use super::{about_file, in_unit, view, MICRO, NANO, PERCENT};
use crate::session::{board_doc, failed, no_project, not_busy, ok, paged, ToolError, ToolResult};

/// Stored steps of one µF (stored in fF).
pub(super) const MICROFARAD: f64 = NANO;
/// Stored steps of one nH (stored in fH).
pub(super) const NANOHENRY: f64 = MICRO;

/// The supply net a call is about; without a name the one the panel shows first.
pub(super) fn supply(
    app: &mut TracetiumApp,
    board: &str,
    args: &Value,
) -> Result<OurId, ToolError> {
    let doc = view(app, board)?.doc;
    let name = args.get("rail").and_then(Value::as_str);
    let wanted = match name {
        Some(name) => doc.nets.iter().find(|n| n.net == name).map(|n| n.id),
        None => rail(&doc, None),
    };
    // of the ticked nets only a supply is a rail
    let found = wanted.filter(|id| rail(&doc, Some(*id)) == Some(*id));
    found.ok_or_else(|| {
        let message = match name {
            Some(name) => format!("{name} is no supply of the setup"),
            None => "The setup has no supply".to_string(),
        };
        ToolError::new("not_found", message).hint(
            "power_get_setup lists the rails; power_set_setup takes a net in with the role supply",
        )
    })
}

pub(super) fn get(app: &mut TracetiumApp, board: &str, args: &Value) -> ToolResult {
    let supply = supply(app, board, args)?;
    let (text, data) = answer(app, board, supply, args)?;
    ok(text, Value::Object(data))
}

/// The input and the results of a rail as every impedance tool answers them, with one sentence about them.
pub(super) fn answer(
    app: &mut TracetiumApp,
    board: &str,
    supply: OurId,
    args: &Value,
) -> Result<(String, Map<String, Value>), ToolError> {
    let z = app.impedance_now(board, supply).map_err(failed)?;
    let mut m = input_json(&z);
    let swept = z.swept();
    let result = swept.map(|s| result_json(&z, s, args)).transpose()?;
    m.insert("result".into(), result.unwrap_or(Value::Null));
    let proposal = z.proposal.as_deref();
    let proposal = proposal.map(|p| proposal_json(p, !z.proposal_fits));
    m.insert("proposal".into(), proposal.unwrap_or(Value::Null));
    let outcome = app.pdn.runs.impedance.get(&(board.to_string(), supply));
    let error = outcome.and_then(|o| o.error.as_ref()).map(|e| &e.text);
    m.insert("last_error".into(), json!(error));
    m.insert("model".into(), json!(MODEL));
    m.insert("beta".into(), json!(tr_pdn_report::NOT_MEASURED));
    let text = format!("{} of {board}: {}", z.net(supply), sentence(&z));
    about_file(app, board, &mut m);
    Ok((text, m))
}

/// What is known about the rail, in one line.
fn sentence(z: &ImpedanceView) -> String {
    let Some(s) = z.swept() else {
        return match (z.blockers.len(), z.read()) {
            (0, None) => "ready to be calculated".into(),
            (0, Some(_)) => "every value is given, not calculated yet".into(),
            (_, None) => format!("nothing is calculated yet, open: {}", z.blockers.join("; ")),
            (_, Some(_)) => format!(
                "the board is read, nothing is calculated, open: {}",
                z.blockers.join("; ")
            ),
        };
    };
    let worst = s.sweep.worst();
    let highest = format!(
        "highest {} at {}",
        si(worst.z.norm(), "Ohm"),
        si(worst.f_hz, "Hz")
    );
    let against = match z.target_ohm {
        None => "no target is given".to_string(),
        Some(t) => match s.sweep.bands_above(t).len() {
            0 => format!("below the target of {}", si(t, "Ohm")),
            n => format!("above the target of {} in {n} range(s)", si(t, "Ohm")),
        },
    };
    let old = match z.swept_fits {
        true => "",
        false => " – outdated: the board or a value changed since",
    };
    format!("{highest}, {against}{old}")
}

/// Six digits: more would claim an accuracy the model does not have.
fn digits(v: f64) -> Value {
    json!(format!("{v:.5e}").parse::<f64>().unwrap_or(v))
}

fn part_values(values: [Option<i64>; 3]) -> Map<String, Value> {
    let [c, r, l] = values;
    let mut m = Map::new();
    m.insert("capacitance_uf".into(), in_unit(c, MICROFARAD));
    m.insert("esr_ohm".into(), in_unit(r, MICRO));
    m.insert("esl_nh".into(), in_unit(l, NANOHENRY));
    m
}

fn input_json(z: &ImpedanceView) -> Map<String, Value> {
    let i = &z.input;
    let regulators = i.regulators.iter().map(|r| {
        json!({"designator": r.component.designator, "output_resistance_ohm": in_unit(r.r_uohm, MICRO),
            "output_inductance_nh": in_unit(r.l_fh, NANOHENRY)})
    });
    let given = i.capacitors.iter().map(|c| {
        let mut m = part_values([c.c_ff, c.esr_uohm, c.esl_fh]);
        m.insert("designator".into(), json!(c.component.designator));
        m.insert("left_out".into(), json!(c.left_out));
        Value::Object(m)
    });
    let candidates = i.candidates.iter().map(|c| {
        let mut m = part_values([c.c_ff, c.esr_uohm, c.esl_fh]);
        m.insert("name".into(), json!(c.name));
        Value::Object(m)
    });
    let names = |all: &[(OurId, String)]| -> Vec<String> {
        all.iter().map(|(_, name)| name.clone()).collect()
    };
    let parts: Vec<&String> = z.parts.iter().map(|(c, _)| &c.designator).collect();
    let maybe = z.maybe.iter();
    let maybe = maybe.map(|(name, _, text)| json!({"designator": name, "text": text}));
    let read = z.read();
    let mut m = Map::new();
    let mut put = |key: &str, v: Value| {
        m.insert(key.into(), v);
    };
    put("rail", json!(z.net(z.supply)));
    put("supplies", json!(names(&z.supplies)));
    put("returns", json!(names(&z.returns)));
    put("parts", json!(parts));
    put("return", json!(i.ret.map(|r| z.net(r))));
    let load = i.load.as_ref().map(|c| &c.designator);
    put("load", json!(load));
    put("load_pin", json!(i.load_pin));
    put("regulators", regulators.collect());
    put("eps_r", in_unit(i.dielectric.eps_r_ppm, MICRO));
    put(
        "loss_tangent",
        in_unit(i.dielectric.loss_tangent_ppm, MICRO),
    );
    put(
        "target",
        json!({"supply_v": in_unit(i.target.supply_uv, MICRO), "rail_v": in_unit(z.rail_uv, MICRO),
            "ripple_percent": in_unit(i.target.ripple_ppm, PERCENT), "step_a": in_unit(i.target.step_ua, MICRO),
            "ohm": z.target_ohm.map(digits)}),
    );
    put("f_min_hz", json!(i.f_min_hz.unwrap_or(F_MIN_HZ)));
    put("f_max_hz", json!(i.f_max_hz.unwrap_or(F_MAX_HZ)));
    put("given_capacitors", given.collect());
    put("candidates", candidates.collect());
    put("board_read", json!(read.is_some()));
    put("read_outdated", json!(read.is_some() && !z.read_fits));
    let eps = read.and_then(|r| r.plane.eps_r).map(digits);
    let loss = read.and_then(|r| r.plane.loss_tangent).map(digits);
    put(
        "board_dielectric",
        json!({"eps_r": eps, "loss_tangent": loss}),
    );
    put("capacitors", z.groups.iter().map(group_json).collect());
    put("maybe_capacitors", maybe.collect());
    put("missing", json!(z.blockers));
    let mut notes = z.notes.clone();
    notes.extend(unused(z));
    put("notes", json!(notes));
    put("free_places", json!(z.places));
    put("offered_parts", json!(z.offered));
    put("proposal_missing", json!(z.proposal_blockers));
    m
}

/// Parts with values of the user that the reading of the board did not take as capacitors.
fn unused(z: &ImpedanceView) -> Option<String> {
    z.read().filter(|_| z.read_fits)?;
    let found = |name: &str| {
        let mut parts = z.groups.iter().flat_map(|g| &g.parts);
        parts.any(|(n, _)| n == name)
    };
    let given = z.input.capacitors.iter().filter(|c| !c.left_out);
    let names = given.map(|c| c.component.designator.as_str());
    let names: Vec<&str> = names.filter(|n| !found(n)).collect();
    (!names.is_empty()).then(|| {
        format!(
            "Not calculated, because the board does not show a capacitor there: {}. A capacitance_uf makes a part \
             with pins on both nets one.",
            names.join(", ")
        )
    })
}

/// Capacitors with the same values: how they were known, and which values are the user's.
fn group_json(g: &Group) -> Value {
    let designators: Vec<&String> = g.parts.iter().map(|(name, _)| name).collect();
    let board = [
        ("capacitance_uf", g.board.c_f, 1e6, MICROFARAD),
        ("esr_ohm", g.board.esr_ohm, 1.0, MICRO),
        ("esl_nh", g.board.esl_h, 1e9, NANOHENRY),
    ];
    let mut m = Map::new();
    let mut from_user = Vec::new();
    for ((key, of_board, scale, unit), own) in board.into_iter().zip(g.given) {
        let value = match own {
            Some(_) => {
                from_user.push(key);
                in_unit(own, unit)
            }
            None => of_board.map_or(Value::Null, |v| digits(v * scale)),
        };
        m.insert(key.into(), value);
    }
    m.insert("designators".into(), json!(designators));
    m.insert("from_user".into(), json!(from_user));
    m.insert("evidence".into(), json!(g.evidence));
    m.insert("fitted".into(), json!(g.fitted));
    m.insert("left_out".into(), json!(g.left_out));
    Value::Object(m)
}

fn result_json(z: &ImpedanceView, s: &Swept, args: &Value) -> Result<Value, ToolError> {
    let point = |f: f64, ohm: f64| json!({"f_hz": digits(f), "ohm": digits(ohm)});
    let resonances = s.sweep.points.iter().filter_map(|p| {
        let kind = match p.extremum? {
            Extremum::Peak => "peak",
            Extremum::Dip => "dip",
        };
        let mut r = point(p.f_hz, p.z.norm());
        r["kind"] = json!(kind);
        if let Some(t) = z.target_ohm {
            r["above_target"] = json!(p.z.norm() > t);
        }
        Some(r)
    });
    let (total, resonances) = paged(resonances.collect(), args);
    let above = z.target_ohm.map(|t| {
        let bands = s.sweep.bands_above(t).into_iter();
        let bands = bands.map(|(a, b)| json!({"from_hz": digits(a), "to_hz": digits(b)}));
        bands.collect::<Vec<Value>>()
    });
    let mut at = Vec::new();
    for f in args
        .get("at_hz")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        let f = f.as_f64().unwrap_or(f64::NAN);
        if !(s.range.f_min_hz..=s.range.f_max_hz).contains(&f) {
            return Err(ToolError::new(
                "invalid",
                format!(
                    "at_hz: {f} is outside the calculated range {} to {}",
                    si(s.range.f_min_hz, "Hz"),
                    si(s.range.f_max_hz, "Hz")
                ),
            ));
        }
        let ohm = s.pdn.impedance(f).map_err(|e| failed(e.to_string()))?;
        let mut v = point(f, ohm.norm());
        v["phase_deg"] = digits(ohm.arg().to_degrees());
        at.push(v);
    }
    let worst = s.sweep.worst();
    let cautions: Vec<String> = s.sweep.cautions.iter().map(ToString::to_string).collect();
    Ok(
        json!({"outdated": !z.swept_fits, "seen_from": s.seen_from, "capacitors": s.capacitors,
        "f_min_hz": s.range.f_min_hz, "f_max_hz": s.range.f_max_hz,
        "highest": point(worst.f_hz, worst.z.norm()), "above_target": above,
        "resonances_total": total, "resonances": resonances, "at": at, "cautions": cautions}),
    )
}

fn proposal_json(p: &Proposal, outdated: bool) -> Value {
    let d = &p.design;
    let add = d
        .added
        .iter()
        .map(|a| json!({"part": a.part_name, "place": a.site_name, "reason": Proposal::reason(a)}));
    let highest = |s: &tr_pdn_ac::Sweep| {
        let w = s.worst();
        json!({"f_hz": digits(w.f_hz), "ohm": digits(w.z.norm())})
    };
    json!({"outdated": outdated, "target_met": d.met, "target_ohm": digits(p.input.target_ohm),
        "verdict": p.verdict(), "add": add.collect::<Vec<Value>>(), "remarks": p.remarks(),
        "highest_before": highest(&d.before), "highest_after": highest(&d.after)})
}

/// A calculation a tool has started: the answer comes when the worker is done.
pub struct Job {
    pub tool: &'static str,
    board: String,
    supply: OurId,
    args: Value,
    /// The results before it; still the same ones afterwards: it was cancelled.
    answer: Option<Arc<Answer>>,
    proposal: Option<Arc<Proposal>>,
}

fn same<T>(a: Option<&Arc<T>>, b: Option<&Arc<T>>) -> bool {
    match (a, b) {
        (Some(a), Some(b)) => Arc::ptr_eq(a, b),
        (a, b) => a.is_none() && b.is_none(),
    }
}

/// Presses `Calculate Impedance` or `Propose Capacitors` for a rail.
pub(crate) fn start(app: &mut TracetiumApp, name: &str, args: &Value) -> Result<Job, ToolError> {
    let p = app.project.as_ref().ok_or_else(no_project)?;
    let board = board_doc(p, args)?;
    not_busy(app)?;
    if app.pdn.runs.running.is_some() {
        let message = "A calculation of the power analysis is under way in the window";
        return Err(
            ToolError::new("busy", message).hint("wait for it, or ask the user to cancel it")
        );
    }
    let supply = supply(app, &board, args)?;
    let left = app.pdn.runs.impedance.get(&(board.clone(), supply));
    let answer = left.and_then(|o| o.answer.clone());
    let proposal = left.and_then(|o| o.proposal.clone());
    let (tool, started) = match name {
        "power_propose_capacitors" => {
            ("power_propose_capacitors", app.run_proposal(&board, supply))
        }
        _ => ("power_run_impedance", app.run_impedance(&board, supply)),
    };
    started.map_err(|e| {
        let lines: Vec<&str> = e.lines().collect();
        ToolError::new("invalid", lines.join("; ")).hint(
            "power_set_impedance gives the values; ask the user for the ones nobody has given",
        )
    })?;
    Ok(Job {
        tool,
        board,
        supply,
        args: args.clone(),
        answer,
        proposal,
    })
}

/// The worker has not answered yet, after waiting this long.
pub(crate) fn running(app: &mut TracetiumApp, job: &Job, most: Duration) -> bool {
    let ours = |app: &TracetiumApp| {
        let run = app.pdn.runs.running.as_ref();
        run.is_some_and(|r| r.board == job.board && r.rail == Some(job.supply))
    };
    ours(app) && !app.wait_power_analysis(most) && ours(app)
}

/// The finished calculation as the tool answers it.
pub(crate) fn finish(app: &mut TracetiumApp, job: &Job) -> ToolResult {
    let left = app.pdn.runs.impedance.get(&(job.board.clone(), job.supply));
    if let Some(e) = left.and_then(|o| o.error.as_ref()) {
        return Err(failed(e.text.clone()));
    }
    let answer = left.and_then(|o| o.answer.as_ref());
    let proposal = left.and_then(|o| o.proposal.as_ref());
    if same(answer, job.answer.as_ref()) && same(proposal, job.proposal.as_ref()) {
        return Err(failed("The calculation was cancelled in the window"));
    }
    let (mut text, data) = self::answer(app, &job.board, job.supply, &job.args)?;
    if let (true, Some(p)) = (
        job.tool == "power_propose_capacitors",
        proposal_verdict(&data),
    ) {
        text = p;
    }
    ok(text, Value::Object(data))
}

fn proposal_verdict(data: &Map<String, Value>) -> Option<String> {
    let verdict = data["proposal"]["verdict"].as_str()?;
    Some(format!(
        "{}: {verdict} (a proposal, nothing was changed)",
        data["rail"].as_str()?
    ))
}

/// The whole calculation in one call, for a server without a window.
pub(super) fn run(app: &mut TracetiumApp, name: &str, args: &Value) -> ToolResult {
    let job = start(app, name, args)?;
    while running(app, &job, Duration::from_secs(1)) {}
    finish(app, &job)
}
