//! Append Sheet Numbers to Local Nets (QUEUE Q-390, `AppendSheetNumberToLocalNets`): a net named by a net label gets the
//! number of the label's sheet, `LOC` → `LOC_20`. MEASURED: the number is the sheet parameter `SheetNumber` as
//! text (`2A` too); no number when it is empty or `*`, on a sheet placed in channels (its names have the channel), for
//! an element of a bus, with a power port on the net, and with a port on the net on the label's own sheet. The number
//! goes before the ending `_P` / `_N` (`USB_P` → `USB_20_P`, with a pair directive or without), so the halves of a
//! pair stay a pair; after every other name (`USB+` → `USB+_20`). Not measured: endings the project adds, `_p` / `_n`.
//!
//! In Global scope one label on several sheets makes one net. Which sheet's number the reference tool takes there was
//! not found out; here it is the first sheet of the project.

use crate::{bus_elements, on_line, Dsu};
use std::collections::{HashMap, HashSet};
use tr_model::sch::{SchKind, Sheet};

/// The number to append on `sheet`, if it has one.
fn number(sheet: &Sheet) -> Option<String> {
    let p = sheet
        .live()
        .find(|o| {
            o.kind == SchKind::Parameter
                && o.owner.is_none()
                && o.name.eq_ignore_ascii_case("SheetNumber")
        })?
        .text
        .trim();
    (!p.is_empty() && p != "*").then(|| p.to_string())
}

/// `name` with the sheet `number`.
pub(crate) fn with_number(name: &str, number: &str) -> String {
    match ["_P", "_N"]
        .iter()
        .find_map(|end| Some((name.strip_suffix(end)?, end)))
    {
        Some((pair, end)) if !pair.is_empty() => format!("{pair}_{number}{end}"),
        _ => format!("{name}_{number}"),
    }
}

/// The names of the bus elements of `sheet`.
fn members(sheet: &Sheet) -> HashSet<String> {
    sheet
        .of_kind(SchKind::NetLabel)
        .filter(|l| {
            sheet
                .live()
                .any(|b| b.kind == SchKind::Bus && b.points.len() >= 2 && on_line(b, l.location))
        })
        .filter_map(|l| bus_elements(&l.text))
        .flatten()
        .collect()
}

/// The labels and ports of the placed sheets.
#[derive(Default)]
pub(crate) struct Numbers {
    /// Node of a label → (placed sheet, number).
    labels: HashMap<usize, (usize, String)>,
    /// (node of a port, placed sheet)
    ports: Vec<(usize, usize)>,
}

impl Numbers {
    /// The placed sheet `inst`, not one of several channels: its net labels as (node, text).
    pub fn sheet<'a>(
        &mut self,
        inst: usize,
        sheet: &Sheet,
        labels: impl Iterator<Item = (usize, &'a str)>,
    ) {
        let Some(number) = number(sheet) else {
            return;
        };
        let members = members(sheet);
        self.labels.extend(
            labels
                .filter(|(_, text)| !members.contains(*text))
                .map(|(n, _)| (n, (inst, number.clone()))),
        );
    }

    pub fn port(&mut self, node: usize, inst: usize) {
        self.ports.push((node, inst));
    }

    /// The number for a net that the label at `node` names, unless a port of the same sheet is on it.
    pub fn of(&self, node: usize, d: &mut Dsu) -> Option<&str> {
        let (inst, number) = self.labels.get(&node)?;
        let net = d.find(node);
        let port = self
            .ports
            .iter()
            .any(|(p, i)| i == inst && d.find(*p) == net);
        (!port).then_some(number.as_str())
    }
}
