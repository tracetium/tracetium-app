//! Separate nets with one name (QUEUE Q-400, Q-390): net labels of one name on sheets that the net identifier scope does
//! not connect, local power ports, an Off Sheet Connector beside a net label. MEASURED: the reference tool keeps them
//! as separate nets of one name and reports each such name.

use crate::{off_sheet, Net, Netlist};
use std::collections::{BTreeMap, BTreeSet};

/// Nets named in one message; the rest are counted.
const SHOWN: usize = 6;

/// Every name that several nets have: (name, the nets). A board knows a net by its name only, so there they
/// would be one: Update PCB puts no pin on such a net ([`crate::sync`]). A net that does not go to the board
/// ([`Netlist::not_on_board`]) is not counted.
pub fn nets_of_one_name(nl: &Netlist) -> Vec<(&str, Vec<&Net>)> {
    let mut by_name: BTreeMap<&str, Vec<&Net>> = BTreeMap::new();
    let left_out = |n: &&Net| {
        let first = n.pins.first();
        let first = first.map(|p| (p.designator.clone(), p.pin.clone()));
        first.is_some_and(|p| nl.not_on_board.contains(&p))
    };
    for n in nl.nets.iter().filter(|n| !left_out(n)) {
        by_name.entry(&n.name).or_default().push(n);
    }
    by_name.retain(|_, same| same.len() > 1);
    by_name.into_iter().collect()
}

/// What to tell the user about the `nets` called `name`: the sheets and a pin of each, and what to do.
pub(crate) fn text(name: &str, nets: &[&Net]) -> String {
    let mut each: Vec<String> = nets.iter().map(|n| place(n)).collect();
    each.sort_by(|a, b| crate::natural(a, b));
    each.truncate(SHOWN);
    if nets.len() > SHOWN {
        each.push(format!("{} more", nets.len() - SHOWN));
    }
    let connector = nets
        .iter()
        .any(|n| n.identifiers.iter().any(|(k, _)| *k == off_sheet::KIND));
    let why = if connector {
        "an off sheet connector joins only connectors and ports, not net labels or power ports"
    } else {
        "on a board they would be one net, so Update PCB leaves their pins alone: connect them on the sheets or rename one"
    };
    format!(
        "{name}: {} separate nets have this name – {}; {why}",
        nets.len(),
        each.join(", ")
    )
}

/// The sheets of a net and its first pin: `A.SchDoc (R1-1 and 2 more pins)`.
fn place(n: &Net) -> String {
    let sheets: BTreeSet<&str> = n.pins.iter().map(|p| p.sheet.as_str()).collect();
    let sheets = sheets.into_iter().collect::<Vec<_>>().join(" + ");
    let Some(p) = n.pins.first() else {
        return "a net without pins".into();
    };
    let more = match n.pins.len() - 1 {
        0 => String::new(),
        1 => " and 1 more pin".into(),
        m => format!(" and {m} more pins"),
    };
    format!("{sheets} ({}-{}{more})", p.designator, p.pin)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::PinRef;

    fn net(pins: &[(&str, &str)]) -> Net {
        Net {
            name: "X".into(),
            named: true,
            pins: pins
                .iter()
                .map(|(d, sheet)| PinRef {
                    designator: d.to_string(),
                    pin: "1".into(),
                    name: String::new(),
                    sheet: sheet.to_string(),
                    electrical: None,
                    object: None,
                })
                .collect(),
            identifiers: Vec::new(),
            no_erc: false,
        }
    }

    #[test]
    fn the_text_names_the_sheets_and_counts_what_it_leaves_out() {
        let (a, b) = (
            net(&[("R1", "A"), ("R2", "A"), ("R3", "C")]),
            net(&[("R4", "B"), ("R5", "B")]),
        );
        assert!(text("X", &[&b, &a]).starts_with(
            "X: 2 separate nets have this name – A + C (R1-1 and 2 more pins), B (R4-1 and 1 more pin); on a board"
        ));
        let many: Vec<Net> = (1..=8).map(|_| net(&[("R1", "A")])).collect();
        let t = text("X", &many.iter().collect::<Vec<_>>());
        assert!(t.starts_with("X: 8 separate nets") && t.contains("A (R1-1), 2 more; "));
        let design = |nets: &[Net]| Netlist {
            nets: nets.to_vec(),
            ..Default::default()
        };
        assert_eq!(nets_of_one_name(&design(&many)).len(), 1);
        assert!(nets_of_one_name(&design(&many[..1])).is_empty());
    }
}
