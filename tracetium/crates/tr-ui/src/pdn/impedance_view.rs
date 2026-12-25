//! What the Impedance part of the panel shows, worked out once per change of the setup, the board or the result.

use std::collections::BTreeMap;
use std::sync::Arc;

use tr_model::our_id::OurId;
use tr_model::Board;
use tr_pdn_ac::{DesignInput, TargetImpedance};
use tr_pdn_ac_extract::{AcInput, Finding};
use tr_pdn_tree::impedance::{CapacitorValues, ImpedanceInput};
use tr_pdn_tree::settings::{ComponentRef, NetRole, PowerNetwork};
use tr_pdn_tree::{edit, problem};

use super::impedance::{self, Answer, Chosen, Plan, Swept, Values};
use super::impedance_session::Outcome;
use super::proposal::{self, Proposal};
use super::view::View;

/// Capacitors with the same values, known for the same reason: they share one set of fields.
#[derive(Debug, Clone, PartialEq)]
pub struct Group {
    pub parts: Vec<(String, ComponentRef)>,
    /// Why they are taken as capacitors.
    pub evidence: String,
    /// What the board says, without the values of the user.
    pub board: Values,
    /// Values of the user: fF, µΩ, fH.
    pub given: [Option<i64>; 3],
    pub fitted: bool,
    pub left_out: bool,
}

/// Everything the Impedance part shows for one rail.
pub struct ImpedanceView {
    pub supply: OurId,
    /// The stored input, or the one the first change starts from.
    pub input: ImpedanceInput,
    /// The ticked nets by role.
    pub supplies: Vec<(OurId, String)>,
    pub returns: Vec<(OurId, String)>,
    /// What can be the load or a regulator, with its comment.
    pub parts: Vec<(ComponentRef, String)>,
    /// µV of the rail in the power tree.
    pub rail_uv: Option<i64>,
    pub target_ohm: Option<f64>,
    pub target: Option<TargetImpedance>,
    /// What has to be done before a calculation.
    pub blockers: Vec<String>,
    /// What a calculation takes, once everything is chosen.
    pub run: Option<(Chosen, Plan)>,
    pub answer: Option<Arc<Answer>>,
    /// The reading is that of the board and the choices of now.
    pub read_fits: bool,
    /// So is the sweep, with the values of now.
    pub swept_fits: bool,
    pub groups: Vec<Group>,
    /// Parts only their designator calls a capacitor, with the text where a capacitance was expected.
    pub maybe: Vec<(String, ComponentRef, String)>,
    /// What the user should know about the reading.
    pub notes: Vec<String>,
    /// The last capacitor proposal, and whether it is one for the values of now.
    pub proposal: Option<Arc<Proposal>>,
    pub proposal_fits: bool,
    /// What a proposal still needs.
    pub proposal_blockers: Vec<String>,
    /// What the search works with, when nothing is missing.
    pub search: Option<DesignInput>,
    /// Free places as `C5 (not fitted)`, and the parts of the rail it can choose from.
    pub places: Vec<String>,
    pub offered: Vec<String>,
}

/// The ticked nets of a role by name.
fn nets(doc: &PowerNetwork, role: NetRole) -> Vec<(OurId, String)> {
    let all = doc.nets.iter().filter(|n| n.role == role);
    let mut out: Vec<_> = all.map(|n| (n.id, n.net.clone())).collect();
    out.sort_by(|a, b| tr_conn::natural(&a.1, &b.1));
    out
}

/// The rail to show: the wanted one while it is a ticked supply, else the first with an input, else the first.
pub fn rail(doc: &PowerNetwork, wanted: Option<OurId>) -> Option<OurId> {
    let supplies = nets(doc, NetRole::Supply);
    let known = |id: &OurId| supplies.iter().any(|(s, _)| s == id);
    let stated = || {
        let first = supplies
            .iter()
            .find(|(id, _)| doc.impedance_of(*id).is_some());
        first.or(supplies.first()).map(|(id, _)| *id)
    };
    wanted.filter(known).or_else(stated)
}

impl ImpedanceView {
    /// `left`: what the runs of the rail have left.
    pub fn new(v: &View, supply: OurId, board: &Board, left: Option<&Outcome>) -> Self {
        let answer = left.and_then(|o| o.answer.clone());
        let proposal = left.and_then(|o| o.proposal.clone());
        let (doc, netlist) = (&v.doc, &v.basis.netlist);
        let returns = nets(doc, NetRole::Ground);
        let mut input = doc.impedance_of(supply).cloned().unwrap_or_else(|| {
            let mut new = ImpedanceInput::new(supply);
            // one return is no choice; it is shown in its list
            if let [(only, _)] = returns[..] {
                new.ret = Some(only);
            }
            new
        });
        // parts by the names they have now, so that they compare equal with those of the design
        let regulators = input.regulators.iter_mut().map(|r| &mut r.component);
        let capacitors = input.capacitors.iter_mut().map(|c| &mut c.component);
        for c in input.load.iter_mut().chain(regulators).chain(capacitors) {
            if let Some(found) = edit::component(netlist, c) {
                *c = edit::component_ref(found);
            }
        }
        let name = |id: Option<OurId>| id.and_then(|id| doc.net(id)).map(|n| n.net.as_str());
        let parts = match (name(Some(supply)), name(input.ret)) {
            (Some(s), Some(r)) => impedance::parts_between(netlist, s, r),
            _ => Vec::new(),
        };
        let rail_uv = v.volts.nets.get(&supply).copied();
        let target = impedance::target(&input.target, rail_uv);
        let prepared = impedance::prepare(doc, &input, netlist, board);
        let (mut blockers, plan) = match &prepared {
            Ok((_, plan)) => (Vec::new(), Some(plan)),
            Err(e) => (e.clone(), None),
        };
        let read = answer.as_ref().map(|a| &a.read);
        let read_fits = match (&prepared, read) {
            (Ok((chosen, _)), Some(r)) => r.fits(board, chosen),
            _ => false,
        };
        let target_ohm = target.and_then(|t| t.ohms().ok());
        let mut swept_fits = false;
        let mut search = Err(vec!["Calculate the impedance first".to_string()]);
        if let (true, Some(plan), Some(a)) = (read_fits, plan, &answer) {
            match plan.network(&a.read.input) {
                Ok(pdn) => {
                    let same = |s: &Swept| s.pdn == pdn && s.range == plan.range;
                    swept_fits = a.swept.as_ref().is_some_and(same);
                    search = proposal::prepare(&pdn, plan, &a.read.input, &input, target_ohm);
                }
                Err(missing) => blockers = missing,
            }
        }
        let given = impedance::given(&input, netlist);
        let reference = |designator: &str| {
            let c = netlist.components.iter();
            let found = c.clone().find(|c| c.designator == designator);
            found.map_or_else(
                || ComponentRef {
                    designator: designator.to_string(),
                    source_key: None,
                },
                edit::component_ref,
            )
        };
        let mut out = ImpedanceView {
            supply,
            supplies: nets(doc, NetRole::Supply),
            returns,
            parts: parts
                .into_iter()
                .map(|p| {
                    let c = edit::component(netlist, &p);
                    let comment = c.map(|c| c.comment.clone()).unwrap_or_default();
                    (p, comment)
                })
                .collect(),
            rail_uv,
            target_ohm,
            target: target.filter(|_| target_ohm.is_some()),
            blockers,
            read_fits,
            swept_fits,
            groups: Vec::new(),
            maybe: Vec::new(),
            notes: Vec::new(),
            proposal_fits: match (&search, &proposal) {
                (Ok(s), Some(p)) => *s == p.input,
                _ => false,
            },
            proposal,
            proposal_blockers: search.as_ref().err().cloned().unwrap_or_default(),
            search: search.ok(),
            places: Vec::new(),
            offered: Vec::new(),
            input,
            answer: answer.clone(),
            run: None,
        };
        if let Some(a) = &answer {
            let read = &a.read.input;
            out.groups = groups(read, &given, &reference);
            for f in &read.findings {
                match f {
                    // these have a field of their own
                    Finding::MissingValue { .. } | Finding::MissingDielectric { .. } => {}
                    Finding::MaybeCapacitor { designator, text } => {
                        out.maybe
                            .push((designator.clone(), reference(designator), text.clone()))
                    }
                    _ => out.notes.push(impedance::sentence(&f.to_string())),
                }
            }
            let mut assumed = read.assumptions.clone();
            assumed.extend(problem::copper_assumptions(&doc.copper));
            let texts = assumed.iter().map(|a| impedance::sentence(&a.detail));
            out.notes.extend(texts);
            if let Some(plan) = plan {
                out.notes.extend(shared_ports(plan, read));
                let places = proposal::places(plan, read).into_iter();
                out.places = places
                    .map(|(s, why)| format!("{} ({why})", s.name))
                    .collect();
                let parts = proposal::known_parts(plan, read).into_iter();
                out.offered = parts.map(|p| p.name).collect();
            }
        }
        out.run = prepared.ok();
        out
    }

    /// The finished sweep, when there is one.
    pub fn swept(&self) -> Option<&Swept> {
        self.answer.as_ref()?.swept.as_ref()
    }

    /// The board was read for this rail.
    pub fn read(&self) -> Option<&AcInput> {
        Some(&self.answer.as_ref()?.read.input)
    }

    /// Name of a ticked net.
    pub fn net(&self, id: OurId) -> &str {
        let mut all = self.supplies.iter().chain(&self.returns);
        all.find(|(n, _)| *n == id).map_or("?", |(_, n)| n)
    }
}

/// A regulator with several vias is split between them.
fn shared_ports(plan: &Plan, input: &AcInput) -> Vec<String> {
    let mut count: BTreeMap<&str, usize> = BTreeMap::new();
    for p in &input.regulators {
        *count.entry(p.designator.as_str()).or_default() += 1;
    }
    let several = count.into_iter().filter(|(_, n)| *n > 1);
    let mut out: Vec<String> = several
        .map(|(name, n)| {
            format!("The output of {name} is divided equally between its {n} vias to the planes.")
        })
        .collect();
    if input.load.len() > 1 {
        out.push(format!(
            "{} has {} vias to the planes; the rail is seen from one of them.",
            plan.load,
            input.load.len()
        ));
    }
    out
}

fn groups(
    input: &AcInput,
    given: &BTreeMap<String, CapacitorValues>,
    reference: &dyn Fn(&str) -> ComponentRef,
) -> Vec<Group> {
    let mut out: Vec<Group> = Vec::new();
    for c in &input.capacitors {
        let own = given.get(&c.designator);
        let evidence: Vec<String> = c.evidence.iter().map(ToString::to_string).collect();
        let stated = own.and_then(|g| g.c_ff).is_some();
        let mut board = Values::of(c, None);
        // the reading took the capacitance of the user, if there was one
        if stated {
            board.c_f = None;
        }
        let new = Group {
            parts: Vec::new(),
            evidence: impedance::sentence(&evidence.join("; ")),
            board,
            given: own.map_or([None; 3], |g| [g.c_ff, g.esr_uohm, g.esl_fh]),
            fitted: c.fitted,
            left_out: own.is_some_and(|g| g.left_out),
        };
        let part = (c.designator.clone(), reference(&c.designator));
        let same = |g: &&mut Group| {
            let parts = Vec::new();
            Group {
                parts,
                ..(**g).clone()
            } == new
        };
        match out.iter_mut().find(same) {
            Some(g) => g.parts.push(part),
            None => out.push(Group {
                parts: vec![part],
                ..new
            }),
        }
    }
    for g in &mut out {
        g.parts.sort_by(|a, b| tr_conn::natural(&a.0, &b.0));
    }
    // the largest capacitance first, places without a part last
    out.sort_by(|a, b| {
        let c = |g: &Group| {
            let own = g.given[0].map(|c| c as f64 / 1e15).or(g.board.c_f);
            own.unwrap_or(f64::INFINITY)
        };
        let first = |g: &Group| (!g.fitted, g.left_out);
        first(a)
            .cmp(&first(b))
            .then_with(|| c(b).total_cmp(&c(a)))
            .then_with(|| tr_conn::natural(&a.parts[0].0, &b.parts[0].0))
    });
    out
}
