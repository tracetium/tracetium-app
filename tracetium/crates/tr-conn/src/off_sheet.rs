//! Off Sheet Connectors (QUEUE Q-400): a record of the power port family with rules of its own, MEASURED in the
//! reference tool on projects of one-pin parts.
//!
//! * A connector joins connectors and ports of its name, upper and lower case being the same. It never joins a net
//!   label or a power port of that name – those stay two nets ([`clashes`]).
//! * On one sheet it always does; across sheets in Automatic / Flat / Global scope; in Hierarchical scope only between
//!   the sheets that ONE sheet symbol names (`A.SchDoc;B.SchDoc`), never between two sheet symbols.
//! * Two ports of different sheets under one such symbol stay apart.
//!
//! UNVERIFIED, so nothing is joined there: a sheet entry of the connector's name; sheets that several symbols name.

use crate::{Dsu, Net};
use std::collections::{BTreeMap, BTreeSet, HashMap};

/// The kind of an Off Sheet Connector in [`Net::identifiers`].
pub const KIND: &str = "Off Sheet Connector";

/// The sheet files a sheet symbol names: `A.SchDoc;B.SchDoc` stands for both.
pub(crate) fn sheet_files(name: &str) -> impl Iterator<Item = &str> {
    name.split(';').map(str::trim).filter(|f| !f.is_empty())
}

/// The placements that share their connectors in Hierarchical scope: for each of `placements` (the sheet it places)
/// the placement that stands for its group. `symbols`: the sheets named by each sheet symbol that names several;
/// `single`: how often a symbol that names one sheet names it.
pub(crate) fn groups(
    placements: &[usize],
    symbols: &[Vec<usize>],
    single: impl Fn(usize) -> usize,
) -> Vec<usize> {
    let mut group: Vec<usize> = (0..placements.len()).collect();
    let symbols: Vec<BTreeSet<usize>> = symbols
        .iter()
        .map(|sheets| sheets.iter().copied().collect())
        .collect();
    let mut named: HashMap<usize, usize> = HashMap::new();
    for &sheet in symbols.iter().flatten() {
        *named.entry(sheet).or_default() += 1;
    }
    let placement: HashMap<usize, usize> = placements
        .iter()
        .enumerate()
        .map(|(i, &s)| (s, i))
        .collect();
    for sheets in &symbols {
        let mut members = sheets
            .iter()
            .filter(|&&s| single(s) == 0 && named.get(&s) == Some(&1))
            .filter_map(|s| placement.get(s).copied());
        if let Some(first) = members.next() {
            for i in members {
                group[i] = first;
            }
        }
    }
    group
}

/// What carries one name in one group of sheets.
#[derive(Default)]
struct Named {
    connectors: Vec<usize>,
    ports: Vec<usize>,
}

/// The connectors and ports of the design by group and name (in lower case).
#[derive(Default)]
pub(crate) struct Links(BTreeMap<(usize, String), Named>);

impl Links {
    fn named(&mut self, group: usize, name: &str) -> Option<&mut Named> {
        // objects without a name have nothing in common
        (!name.is_empty()).then(|| {
            self.0
                .entry((group, name.to_ascii_lowercase()))
                .or_default()
        })
    }

    pub(crate) fn connector(&mut self, group: usize, name: &str, node: usize) {
        if let Some(n) = self.named(group, name) {
            n.connectors.push(node);
        }
    }

    pub(crate) fn port(&mut self, group: usize, name: &str, node: usize) {
        if let Some(n) = self.named(group, name) {
            n.ports.push(node);
        }
    }

    /// Join every connector with the connectors and ports of its name. Ports without a connector are left alone.
    pub(crate) fn join(self, d: &mut Dsu) {
        for named in self.0.into_values() {
            if let Some((&first, rest)) = named.connectors.split_first() {
                for &n in rest.iter().chain(&named.ports) {
                    d.union(first, n);
                }
            }
        }
    }
}

/// Separate nets with one name because a connector does not join what else is called so: (name, the nets). A board
/// knows a net by its name only, so there they would be one.
pub fn clashes(nets: &[Net]) -> Vec<(&str, Vec<&Net>)> {
    let mut by_name: BTreeMap<&str, Vec<&Net>> = BTreeMap::new();
    for n in nets {
        by_name.entry(&n.name).or_default().push(n);
    }
    by_name
        .into_iter()
        .filter(|(_, same)| {
            same.len() > 1
                && same
                    .iter()
                    .any(|n| n.identifiers.iter().any(|(k, _)| *k == KIND))
        })
        .collect()
}

/// What to tell the user about the `count` nets called `name` of [`clashes`].
pub(crate) fn clash_text(name: &str, count: usize) -> String {
    format!(
        "{name}: {count} separate nets have this name – an off sheet connector joins only connectors and ports, not \
         net labels or power ports"
    )
}
