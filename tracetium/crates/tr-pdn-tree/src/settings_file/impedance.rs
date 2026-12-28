//! The key `impedance` of the file ([`crate::impedance`]).

use super::*;
use crate::impedance::{
    CandidatePart, CapacitorValues, DielectricValues, ImpedanceInput, OutputModel, Target,
};

pub(super) fn write(i: &ImpedanceInput) -> Node {
    let target = object(vec![
        ("supply_uv", number(i.target.supply_uv)),
        ("ripple_ppm", number(i.target.ripple_ppm)),
        ("step_ua", number(i.target.step_ua)),
    ]);
    let dielectric = object(vec![
        ("eps_r_ppm", number(i.dielectric.eps_r_ppm)),
        ("loss_tangent_ppm", number(i.dielectric.loss_tangent_ppm)),
    ]);
    let regulators = i.regulators.iter().map(|r| {
        object(vec![
            ("component", component(&r.component)),
            ("r_uohm", number(r.r_uohm)),
            ("l_fh", number(r.l_fh)),
        ])
    });
    let capacitors = i.capacitors.iter().map(|c| {
        object(vec![
            ("component", component(&c.component)),
            ("c_ff", number(c.c_ff)),
            ("esr_uohm", number(c.esr_uohm)),
            ("esl_fh", number(c.esl_fh)),
            ("left_out", node(Val::Bool(c.left_out))),
        ])
    });
    let mut keys = vec![
        ("supply", text(i.supply)),
        ("return", i.ret.map_or(node(Val::Null), text)),
        ("load", i.load.as_ref().map_or(node(Val::Null), component)),
        ("load_pin", text_or_null(i.load_pin.as_ref())),
        ("regulators", list(regulators)),
        ("dielectric", dielectric),
        ("capacitors", list(capacitors)),
        ("target", target),
        ("f_min_hz", number(i.f_min_hz)),
        ("f_max_hz", number(i.f_max_hz)),
    ];
    if !i.candidates.is_empty() {
        let candidates = i.candidates.iter().map(|c| {
            object(vec![
                ("name", text(&c.name)),
                ("c_ff", number(c.c_ff)),
                ("esr_uohm", number(c.esr_uohm)),
                ("esl_fh", number(c.esl_fh)),
            ])
        });
        keys.push(("candidates", list(candidates)));
    }
    object(keys)
}

/// The key `candidates` came with this version.
const CANDIDATES: i64 = 3;

/// The oldest version that has every key the document needs.
pub(super) fn version(all: &[ImpedanceInput]) -> i64 {
    match all.iter().any(|i| !i.candidates.is_empty()) {
        true => CANDIDATES,
        false => 2,
    }
}

pub(super) fn read(i: &At<'_>, version: i64) -> Result<ImpedanceInput, SettingsError> {
    let known = [
        "supply",
        "return",
        "load",
        "load_pin",
        "regulators",
        "dielectric",
        "capacitors",
        "target",
        "f_min_hz",
        "f_max_hz",
        "candidates",
    ];
    let first = known.len() - 1;
    i.only(match version < CANDIDATES {
        true => &known[..first],
        false => &known,
    })?;
    let ret = i.get("return")?;
    let load = i.get("load")?;
    let given = |at: &At<'_>| at.node.val != Val::Null;
    let dielectric = i.get("dielectric")?;
    dielectric.only(&["eps_r_ppm", "loss_tangent_ppm"])?;
    let target = i.get("target")?;
    target.only(&["supply_uv", "ripple_ppm", "step_ua"])?;
    let int = |at: &At<'_>, key: &str| at.get(key)?.int_or_null();
    Ok(ImpedanceInput {
        supply: i.get("supply")?.id(IdKind::PowerRail)?,
        ret: given(&ret).then(|| ret.id(IdKind::PowerRail)).transpose()?,
        load: given(&load).then(|| load.component()).transpose()?,
        load_pin: i.get("load_pin")?.text_or_null()?,
        regulators: i
            .get("regulators")?
            .items()?
            .iter()
            .map(|r| {
                r.only(&["component", "r_uohm", "l_fh"])?;
                Ok(OutputModel {
                    component: r.get("component")?.component()?,
                    r_uohm: int(r, "r_uohm")?,
                    l_fh: int(r, "l_fh")?,
                })
            })
            .collect::<Result<_, _>>()?,
        dielectric: DielectricValues {
            eps_r_ppm: int(&dielectric, "eps_r_ppm")?,
            loss_tangent_ppm: int(&dielectric, "loss_tangent_ppm")?,
        },
        capacitors: i
            .get("capacitors")?
            .items()?
            .iter()
            .map(|c| {
                c.only(&["component", "c_ff", "esr_uohm", "esl_fh", "left_out"])?;
                let left_out = c.get("left_out")?;
                Ok(CapacitorValues {
                    component: c.get("component")?.component()?,
                    c_ff: int(c, "c_ff")?,
                    esr_uohm: int(c, "esr_uohm")?,
                    esl_fh: int(c, "esl_fh")?,
                    left_out: match left_out.node.val {
                        Val::Bool(b) => b,
                        _ => return Err(left_out.wrong("true or false")),
                    },
                })
            })
            .collect::<Result<_, _>>()?,
        target: Target {
            supply_uv: int(&target, "supply_uv")?,
            ripple_ppm: int(&target, "ripple_ppm")?,
            step_ua: int(&target, "step_ua")?,
        },
        candidates: match i.find("candidates")? {
            Some(all) => all
                .items()?
                .iter()
                .map(|c| {
                    c.only(&["name", "c_ff", "esr_uohm", "esl_fh"])?;
                    Ok(CandidatePart {
                        name: c.get("name")?.text()?.to_string(),
                        c_ff: int(c, "c_ff")?,
                        esr_uohm: int(c, "esr_uohm")?,
                        esl_fh: int(c, "esl_fh")?,
                    })
                })
                .collect::<Result<_, _>>()?,
            None => Vec::new(),
        },
        f_min_hz: int(i, "f_min_hz")?,
        f_max_hz: int(i, "f_max_hz")?,
    })
}
