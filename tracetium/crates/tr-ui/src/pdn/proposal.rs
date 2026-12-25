//! The capacitor proposal of a rail without the window: free places of the board, parts to choose from and the search
//! of `tr-pdn-ac`. It is text for the user; neither the board nor the setup is changed by it.

use std::sync::atomic::{AtomicBool, Ordering};

use tr_pdn_ac::{
    design_unless, Capacitor, Design, DesignInput, Pdn, Site, Step as Added, MAX_ADDED,
};
use tr_pdn_ac_extract::AcInput;
use tr_pdn_tree::impedance::ImpedanceInput;

use super::impedance::{self, femto, micro, si, Plan, Values};
use super::run::{RunError, Stage};

/// A finished search and what it was made from.
#[derive(Debug)]
pub struct Proposal {
    pub input: DesignInput,
    pub design: Design,
}

/// A place for one capacitor, and why it is free.
pub fn places(plan: &Plan, read: &AcInput) -> Vec<(Site, &'static str)> {
    let free =
        |c: &tr_pdn_ac_extract::BoardCapacitor| match (c.fitted, plan.left_out(&c.designator)) {
            (false, _) => Some("not fitted"),
            (true, true) => Some("left out"),
            (true, false) => None,
        };
    let all = read.capacitors.iter();
    all.filter_map(|c| {
        let site = Site {
            name: c.designator.clone(),
            port: c.port,
            mount_l_h: c.mount_l_h,
        };
        Some((site, free(c)?))
    })
    .collect()
}

/// The parts of the rail whose values are all known, each kind once: `100 nF like C2`.
pub fn known_parts(plan: &Plan, read: &AcInput) -> Vec<Capacitor> {
    let mut out: Vec<Capacitor> = Vec::new();
    for c in &read.capacitors {
        let v = Values::of(c, plan.capacitors.get(&c.designator));
        let (Some(c_f), Some(esr_ohm), Some(esl_h)) = (v.c_f, v.esr_ohm, v.esl_h) else {
            continue;
        };
        let same = |o: &Capacitor| (o.c_f, o.esr_ohm, o.esl_h) == (c_f, esr_ohm, esl_h);
        if !out.iter().any(same) {
            out.push(Capacitor {
                name: format!("{} like {}", si(c_f, "F"), c.designator),
                c_f,
                esr_ohm,
                esl_h,
            });
        }
    }
    out
}

/// What the search works with. `Err`: everything that is missing for it.
pub fn prepare(
    pdn: &Pdn,
    plan: &Plan,
    read: &AcInput,
    z: &ImpedanceInput,
    target_ohm: Option<f64>,
) -> Result<DesignInput, Vec<String>> {
    let mut missing = Vec::new();
    if target_ohm.is_none() {
        missing.push("The target needs voltage, ripple and current step".to_string());
    }
    let sites: Vec<Site> = places(plan, read).into_iter().map(|(s, _)| s).collect();
    if sites.is_empty() {
        let text = "No free place: untick a capacitor that may change, or mark a place on the board as not fitted";
        missing.push(text.into());
    }
    let mut parts = known_parts(plan, read);
    for c in &z.candidates {
        let v = Values {
            c_f: c.c_ff.map(femto),
            esr_ohm: c.esr_uohm.map(micro),
            esl_h: c.esl_fh.map(femto),
        };
        match (v.c_f, v.esr_ohm, v.esl_h) {
            (Some(c_f), Some(esr_ohm), Some(esl_h)) => parts.push(Capacitor {
                name: c.name.clone(),
                c_f,
                esr_ohm,
                esl_h,
            }),
            _ => missing.push(format!("{}: {} missing", c.name, v.missing().join(", "))),
        }
    }
    if parts.is_empty() && z.candidates.is_empty() {
        missing.push("No part to choose from: add one with its values".into());
    }
    let Some(target_ohm) = target_ohm.filter(|_| missing.is_empty()) else {
        return Err(missing);
    };
    Ok(DesignInput {
        pdn: pdn.clone(),
        target_ohm,
        range: plan.range,
        parts,
        max_added: sites.len().min(MAX_ADDED),
        sites,
    })
}

/// Searches. `None`: cancelled.
pub fn search(
    input: DesignInput,
    cancel: &AtomicBool,
    stage: &dyn Fn(Stage),
) -> Option<Result<Proposal, RunError>> {
    stage(Stage::Proposal);
    match design_unless(&input, &|| cancel.load(Ordering::Relaxed)) {
        Ok(design) => Some(Ok(Proposal {
            design: design?,
            input,
        })),
        Err(e) => Some(Err(RunError {
            text: impedance::sentence(&e.to_string()),
            way: None,
        })),
    }
}

impl Proposal {
    /// What came out, in one sentence.
    pub fn verdict(&self) -> String {
        let d = &self.design;
        let worst = d.after.worst();
        let goal = si(self.input.target_ohm, "Ohm");
        let highest = format!(
            "highest {} at {}",
            si(worst.z.norm(), "Ohm"),
            si(worst.f_hz, "Hz")
        );
        match (d.met, d.added.len()) {
            (true, 0) => format!("Nothing to add: the rail stays below {goal}, {highest}"),
            (true, n) => format!("With {} the rail stays below {goal}, {highest}", count(n)),
            (false, 0) => format!(
                "Target of {goal} not reached: no part at a free place improves the rail, {highest}"
            ),
            (false, n) => format!(
                "Target of {goal} not reached: the search found no better set than {}, {highest}. \
                 That is no proof that there is none.",
                count(n)
            ),
        }
    }

    /// Why a capacitor is in the proposal.
    pub fn reason(step: &Added) -> String {
        let (f0, before) = step.worst_before;
        let (f1, after) = step.worst_after;
        format!(
            "Resonance {}. Before: {} times the target at {}. After: at most {} times at {}.",
            si(step.resonance_hz, "Hz"),
            times(before),
            si(f0, "Hz"),
            times(after),
            si(f1, "Hz")
        )
    }

    /// What no part can mend, and what was tried in vain.
    pub fn remarks(&self) -> Vec<String> {
        let mut out = Vec::new();
        if let Some(f) = self.design.connection_limit_hz {
            out.push(format!(
                "From {} up even ideal capacitors at every free place would miss the target: only closer places, \
                 shorter connections or a thinner dielectric help there.",
                si(f, "Hz")
            ));
        }
        let gone = self.design.removed.iter();
        let gone: Vec<String> = gone
            .map(|r| format!("{} at {}", r.part_name, r.site_name))
            .collect();
        if !gone.is_empty() {
            out.push(format!(
                "Tried and not needed in the end: {}.",
                gone.join(", ")
            ));
        }
        out
    }
}

fn count(n: usize) -> String {
    match n {
        1 => "1 capacitor".into(),
        n => format!("{n} capacitors"),
    }
}

/// A ratio that never rounds a value above 1 down to it.
fn times(ratio: f64) -> String {
    match ratio {
        r if r > 1.0 && r < 1.01 => "just over 1".into(),
        r => format!("{r:.2}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_ratio_over_the_target_is_never_shown_as_one() {
        assert_eq!(times(1.0), "1.00");
        assert_eq!(times(1.001), "just over 1");
        assert_eq!(times(0.999), "1.00");
        assert_eq!(times(12.345), "12.35");
    }
}
