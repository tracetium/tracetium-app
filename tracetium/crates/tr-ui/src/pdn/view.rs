//! What the Power Analysis panel shows, worked out once per change of the setup or the design.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use tr_model::our_id::OurId;
use tr_pdn_tree::check::{check, Finding, Severity};
use tr_pdn_tree::edit::{self, Candidate};
use tr_pdn_tree::propose::{Confidence, NetProposal, Reason, Role};
use tr_pdn_tree::rail::{draws, voltages, Draw, Voltages};
use tr_pdn_tree::settings::{NetRole, PowerNetwork};
use tr_pdn_tree::tree::{self, Branch};

use super::setup::Basis;

/// The reason text of a net that only its name proposes.
pub const NAME_ONLY: &str = "Name only - please confirm";

/// A step of the panel.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Step {
    #[default]
    Rails,
    Devices,
    Limits,
    Results,
    /// Not a step of the voltage drop: the impedance over frequency, which needs the nets only.
    Impedance,
}

/// Something that has to be done before a calculation, and where.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Blocker {
    pub step: Step,
    pub text: String,
}

/// A row of the table of nets.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NetRow {
    pub net: String,
    /// In the analysis.
    pub ticked: bool,
    /// The role it has, or would get.
    pub role: NetRole,
    /// µV against the return.
    pub voltage: Option<i64>,
    pub why: String,
    /// Proposed for more than its name, a pin count or a near-zero resistor, and the drawing says its role.
    pub sure: bool,
}

/// A line of the table of sources and loads.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Line {
    /// A heading above lines that are not part of the tree.
    Heading(&'static str),
    Device {
        id: OurId,
        depth: usize,
    },
    /// A rail below what feeds it, with the total of its loads.
    Rail {
        net: OurId,
        depth: usize,
    },
}

/// Everything the panel shows for one board.
pub struct View {
    pub board: String,
    pub doc: PowerNetwork,
    pub basis: Arc<Basis>,
    pub volts: Voltages,
    pub draws: BTreeMap<OurId, Draw>,
    pub nets: Vec<NetRow>,
    pub lines: Vec<Line>,
    /// Components on the ticked nets that no device stands for.
    pub candidates: Vec<Candidate>,
    pub blockers: Vec<Blocker>,
    /// Worth a look, but no reason to stop.
    pub notes: Vec<String>,
}

impl View {
    pub fn new(board: &str, doc: PowerNetwork, basis: Arc<Basis>) -> View {
        let tree = tree::build(&doc);
        let volts = voltages(&doc);
        let draws = draws(&doc, &tree, &volts);
        let mut lines = Vec::new();
        for b in &tree.roots {
            branch(b, 0, &mut lines);
        }
        let shown: BTreeSet<OurId> = lines
            .iter()
            .filter_map(|l| match l {
                Line::Device { id, .. } => Some(*id),
                _ => None,
            })
            .collect();
        let rest = |unfed: bool| {
            let ids = doc.devices.iter().map(|d| d.id);
            // not in the order of the document: a saved file has another one
            let mut ids: Vec<OurId> = ids
                .filter(|id| !shown.contains(id) && tree.unfed.contains(id) == unfed)
                .collect();
            ids.sort_by(|a, b| tr_conn::natural(designator(&doc, *a), designator(&doc, *b)));
            ids.into_iter()
                .map(|id| Line::Device { id, depth: 0 })
                .collect::<Vec<_>>()
        };
        for (heading, part) in [
            ("Not fed by a source yet", rest(true)),
            ("In the return", rest(false)),
        ] {
            if !part.is_empty() {
                lines.push(Line::Heading(heading));
                lines.extend(part);
            }
        }
        let findings = check(&doc, &basis.netlist);
        View {
            board: board.to_string(),
            nets: net_rows(&doc, &basis, &volts),
            candidates: edit::candidates(&doc, &basis.netlist),
            blockers: blockers(&doc, &basis, &volts, &findings),
            notes: findings
                .iter()
                .filter(|f| f.severity() == Severity::Note)
                .map(|f| f.describe(&doc))
                .collect(),
            volts,
            draws,
            lines,
            doc,
            basis,
        }
    }

    /// The step has something missing.
    pub fn open(&self, step: Step) -> bool {
        self.blockers.iter().any(|b| b.step == step)
    }
}

fn designator(doc: &PowerNetwork, id: OurId) -> &str {
    let d = doc.devices.iter().find(|d| d.id == id);
    d.map_or("?", |d| d.component.designator.as_str())
}

/// Lines of the tree, which has its own fixed order.
fn branch(b: &Branch, depth: usize, out: &mut Vec<Line>) {
    let id = b.device;
    out.push(Line::Device { id, depth });
    let Some(net) = b.feeds.filter(|_| !b.again) else {
        return;
    };
    out.push(Line::Rail { net, depth });
    for c in &b.children {
        branch(c, depth + 1, out);
    }
}

/// The role a net would get, and whether that is more than a guess the user has to look at. Many a drawing gives the
/// ground net the bar symbol of a supply, so a name that contradicts the symbol makes it a guess.
fn role_of(p: &NetProposal) -> (NetRole, bool) {
    let name = p.net.to_ascii_uppercase();
    let named_ground = name.contains("GND") || name.starts_with("VSS");
    match p.role {
        Some(Role::Ground) => (NetRole::Ground, true),
        Some(Role::Supply) if !named_ground => (NetRole::Supply, true),
        _ if named_ground => (NetRole::Ground, false),
        _ => (NetRole::Supply, false),
    }
}

fn why(p: &NetProposal) -> String {
    let more = |r: &&Reason| !matches!(r, Reason::Name { .. });
    let texts: Vec<String> = p
        .reasons
        .iter()
        .filter(more)
        .map(Reason::describe)
        .collect();
    match (texts.is_empty(), p.confidence) {
        (true, _) => NAME_ONLY.to_string(),
        (_, Confidence::Weak) => format!("{} - please confirm", texts.join("; ")),
        _ => texts.join("; "),
    }
}

/// Proposals and the nets the user chose, what is ticked first.
fn net_rows(doc: &PowerNetwork, basis: &Basis, volts: &Voltages) -> Vec<NetRow> {
    let mut rows: Vec<NetRow> = Vec::new();
    for p in &basis.proposals.nets {
        let (role, said) = role_of(p);
        rows.push(NetRow {
            net: p.net.clone(),
            ticked: false,
            role,
            voltage: None,
            why: why(p),
            sure: p.confidence > Confidence::Weak && said,
        });
    }
    let mut chosen: Vec<_> = doc.nets.iter().collect();
    chosen.retain(|n| n.role != NetRole::NotPower);
    chosen.sort_by(|a, b| tr_conn::natural(&a.net, &b.net));
    for n in chosen {
        let i = match rows.iter().position(|r| r.net == n.net) {
            Some(i) => i,
            None => {
                rows.push(NetRow {
                    net: n.net.clone(),
                    ticked: false,
                    role: n.role,
                    voltage: None,
                    why: "Added by you".to_string(),
                    sure: false,
                });
                rows.len() - 1
            }
        };
        rows[i].ticked = true;
        rows[i].role = n.role;
        rows[i].voltage = volts.nets.get(&n.id).copied();
    }
    for n in doc.nets.iter().filter(|n| n.role == NetRole::NotPower) {
        if let Some(r) = rows.iter_mut().find(|r| r.net == n.net) {
            r.sure = false;
        }
    }
    rows
}

fn blockers(
    doc: &PowerNetwork,
    basis: &Basis,
    volts: &Voltages,
    findings: &[Finding],
) -> Vec<Blocker> {
    let mut out = Vec::new();
    let mut say = |step, text: String| {
        let b = Blocker { step, text };
        if !out.contains(&b) {
            out.push(b);
        }
    };
    let of = |role: NetRole| doc.nets.iter().filter(move |n| n.role == role);
    if of(NetRole::Supply).next().is_none() {
        say(Step::Rails, "No supply net is ticked".into());
        return out;
    }
    if of(NetRole::Ground).next().is_none() {
        for n in of(NetRole::Supply) {
            say(Step::Rails, format!("{} has no return net", n.net));
        }
    }
    for n in of(NetRole::Supply).chain(of(NetRole::Ground)) {
        if !basis.board_nets.contains(&n.net) {
            say(Step::Rails, format!("The board has no net {}", n.net));
        }
    }
    if doc.devices.is_empty() {
        say(Step::Devices, "There is no source yet".into());
    }
    for f in findings.iter().filter(|f| f.severity() == Severity::Error) {
        let step = match f {
            Finding::NetMissing { .. } => Step::Rails,
            _ => Step::Devices,
        };
        say(step, f.describe(doc));
    }
    for id in &volts.conflicts {
        let name = designator(doc, *id);
        say(
            Step::Devices,
            format!("{name}: its voltage does not fit the other sources"),
        );
    }
    let thin = basis.layers.iter().filter(|(_, nm)| *nm <= 0);
    let mut named = false;
    for (layer, _) in thin {
        named = true;
        say(Step::Limits, format!("{layer}: copper thickness missing"));
    }
    if let Some(e) = basis.stack_fault.as_ref().filter(|_| !named) {
        say(Step::Limits, format!("Layer stack: {e}"));
    }
    if doc.copper.plating_nm.is_none() {
        let holes: Vec<&str> = of(NetRole::Supply)
            .chain(of(NetRole::Ground))
            .filter(|n| basis.plated_nets.contains(&n.net))
            .map(|n| n.net.as_str())
            .collect();
        if !holes.is_empty() {
            say(
                Step::Limits,
                format!("Via plating missing: {} has plated holes", holes.join(", ")),
            );
        }
    }
    out
}
