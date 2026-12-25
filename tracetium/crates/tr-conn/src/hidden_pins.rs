//! Hidden pins, MEASURED in the reference tool on projects of one-pin parts (Q-498).
//!
//! * The net is the text of the parameter record `HiddenNetName` that the pin owns. A key of that name in the pin
//!   itself names nothing, and neither does the name of the pin.
//! * A hidden pin joins by that name only, never by its place: a wire, pin or power port drawn over it is another net.
//!   Without a net name it is on no net.
//! * It joins like a power port: every hidden pin and power port of the name, in Strict Hierarchical scope only those
//!   of its sheet. It also joins the net labels of the name on its sheet, in Global scope on every sheet. It never joins a
//!   port. Upper and lower case are the same; the net is written like the power port or label.
//!
//! UNVERIFIED: sheets placed several times (each placement counts as a sheet of its own).

use crate::{Dsu, Scope};
use std::collections::{HashMap, HashSet};
use tr_model::sch::{SchKind, SchObject, Sheet};

/// The net that `pin` names, whether the pin is hidden or not.
pub(crate) fn net<'a>(sheet: &'a Sheet, pin: &SchObject) -> Option<&'a str> {
    sheet
        .children(pin.id)
        .find(|o| o.kind == SchKind::Parameter && o.name.eq_ignore_ascii_case("HiddenNetName"))
        .map(|o| o.text.as_str())
        .filter(|text| !text.is_empty())
}

/// The form of a net name in which upper and lower case are the same.
pub(crate) fn same_case(name: &str) -> String {
    name.to_lowercase()
}

/// A net identifier as drawn: (node, kind, text).
type Ident = (usize, &'static str, String);

/// The hidden pins of the design by the name of their net.
#[derive(Default)]
pub(crate) struct Links {
    /// Name in [`same_case`] → (placement of the sheet, node).
    pins: HashMap<String, Vec<(usize, usize)>>,
    /// (index of the first identifier, placement of the sheet it is on), ascending.
    sheets: Vec<(usize, usize)>,
}

impl Links {
    /// The identifiers from index `first` on are on the sheet of placement `placement`.
    pub(crate) fn sheet_from(&mut self, placement: usize, first: usize) {
        self.sheets.push((first, placement));
    }

    pub(crate) fn pin(&mut self, placement: usize, net: &str, node: usize) {
        let named = self.pins.entry(same_case(net)).or_default();
        named.push((placement, node));
    }

    /// Joins every pin with what its name reaches.
    pub(crate) fn join(&self, d: &mut Dsu, idents: &[Ident], scope: Scope) {
        if self.pins.is_empty() {
            return;
        }
        let everywhere = scope != Scope::StrictHierarchical;
        for pins in self.pins.values() {
            for (i, (placement, node)) in pins.iter().enumerate() {
                let reached = |(p, _): &&(usize, usize)| everywhere || p == placement;
                if let Some((_, other)) = pins[..i].iter().find(reached) {
                    d.union(*other, *node);
                }
            }
        }
        for (i, (ident, kind, text)) in idents.iter().enumerate() {
            let every_sheet = match *kind {
                "Power Port" => everywhere,
                "Net Label" => scope == Scope::Global,
                _ => continue,
            };
            let Some(pins) = self.pins.get(&same_case(text)) else {
                continue;
            };
            let after = self.sheets.partition_point(|(first, _)| *first <= i);
            let sheet = after.checked_sub(1).map(|at| self.sheets[at].1);
            for (placement, node) in pins {
                if every_sheet || Some(*placement) == sheet {
                    d.union(*ident, *node);
                }
            }
        }
    }

    /// The pins whose net has a power port or net label, which writes its name.
    pub(crate) fn named_by_others(&self, d: &mut Dsu, idents: &[Ident]) -> Vec<usize> {
        if self.pins.is_empty() {
            return Vec::new();
        }
        let writes = |kind: &str| matches!(kind, "Power Port" | "Net Label");
        let written = idents.iter().filter(|(_, kind, _)| writes(kind));
        let written: HashSet<usize> = written.map(|(n, _, _)| d.find(*n)).collect();
        let pins = self.pins.values().flatten().map(|(_, node)| *node);
        pins.filter(|n| written.contains(&d.find(*n))).collect()
    }
}
