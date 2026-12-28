//! How the connector references of an assembly ([`crate::assembly`]) relate to the components of a board that was
//! read from its own file. Nothing here reads a file or changes an assembly: the functions take
//! a read [`Board`] and say what an edit would store.
//!
//! * [`board_components`] – what a board gives for each placed component: designator, the file's own identity of
//!   the component (`source_key`, when the file has one), its pin numbers, and whether it is marked as a system
//!   connector (a parameter `System` with the value `Connector`, compared without case);
//! * [`connector_candidates`] – the components Import Connectors offers: the marked ones, or – when the board marks
//!   none – the ones whose designator starts with `J`, `P`, `X`, `CN`, `CON` or `CONN` followed by a digit
//!   ([`crate::assembly_connector`] tells which of them are likely connectors and why);
//! * [`resolve`] – after a board was read again: which component each stored reference now means. The source key
//!   decides first (a renamed connector is followed), then the designator; a reference that matches nothing is kept
//!   as it is and reported as unresolved – it is never dropped.

use std::collections::BTreeSet;

use crate::assembly::{pin_order, ConnectorRef, ConnectorState};
use crate::board::Board;
use crate::ids::ComponentId;
use crate::our_id::OurId;

/// One placed component of a board, as far as an assembly needs it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BoardComponent {
    pub designator: String,
    /// The board file's own identity of the component (survives a designator change); `None` when the file has none.
    pub source_key: Option<String>,
    /// Footprint name and comment as the board has them (each may be empty): shown to the user, never stored.
    pub footprint: String,
    pub comment: String,
    /// Pin numbers (pad names), each once, in [`pin_order`]; pads without a name are left out.
    pub pins: Vec<String>,
    /// The component carries the parameter `System` = `Connector`.
    pub system_connector: bool,
}

impl BoardComponent {
    /// What a connector reference to this component stores.
    pub fn state(&self) -> ConnectorState {
        ConnectorState {
            designator: self.designator.clone(),
            source_key: self.source_key.clone(),
            pins: self.pins.clone(),
        }
    }
}

fn usable(text: &str) -> bool {
    !text.is_empty() && !text.chars().any(char::is_control)
}

fn is_system_connector<'a>(mut parameters: impl Iterator<Item = (&'a str, &'a str)>) -> bool {
    parameters.any(|(name, value)| {
        name.trim().eq_ignore_ascii_case("System") && value.trim().eq_ignore_ascii_case("Connector")
    })
}

/// The components of `board` in designator order ([`pin_order`]). A component without a usable designator (empty,
/// control characters) cannot be referenced and is left out.
pub fn board_components(board: &Board) -> Vec<BoardComponent> {
    let mut pins: std::collections::BTreeMap<ComponentId, Vec<&str>> = Default::default();
    for pad in board.pads().iter() {
        if let Some(c) = pad.component {
            if usable(&pad.name) {
                pins.entry(c).or_default().push(pad.name.as_str());
            }
        }
    }
    let mut list: Vec<BoardComponent> = board
        .components()
        .iter()
        .filter(|c| usable(&c.designator))
        .map(|c| {
            let mut own: Vec<String> = pins
                .remove(&c.id)
                .unwrap_or_default()
                .into_iter()
                .map(str::to_string)
                .collect();
            own.sort_by(|a, b| pin_order(a, b));
            own.dedup();
            let marked =
                is_system_connector(c.parameters.iter().map(|(k, v)| (k.as_str(), v.as_str())))
                    || c.user_parameters.as_ref().is_some_and(|list| {
                        is_system_connector(list.iter().map(|(k, v)| (k.as_str(), v.as_str())))
                    });
            BoardComponent {
                designator: c.designator.clone(),
                source_key: c
                    .source
                    .as_ref()
                    .map(|s| s.unique_id.clone())
                    .filter(|key| usable(key)),
                footprint: c.footprint.clone(),
                comment: c.comment.clone(),
                pins: own,
                system_connector: marked,
            }
        })
        .collect();
    list.sort_by(|a, b| pin_order(&a.designator, &b.designator));
    list
}

/// Why [`connector_candidates`] lists what it lists.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CandidateRule {
    /// The board marks its connectors (parameter `System` = `Connector`): exactly those.
    System,
    /// The board marks none: components whose designator starts with `J`, `P`, `X`, `CN`, `CON` or `CONN` and a digit
    /// – offered with the likely ones ticked.
    Prefix,
}

/// The components Import Connectors offers for one board.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Candidates<'a> {
    pub rule: CandidateRule,
    pub list: Vec<&'a BoardComponent>,
}

/// `J1`, `P12`, `X3`, `CN2` – the letters, then a digit (`PS1`, `JP1`, `XTAL1` are not offered).
pub fn has_connector_prefix(designator: &str) -> bool {
    let letters = designator
        .bytes()
        .take_while(u8::is_ascii_alphabetic)
        .count();
    let (prefix, rest) = designator.split_at(letters);
    rest.bytes().next().is_some_and(|c| c.is_ascii_digit())
        && ["J", "P", "X", "CN", "CON", "CONN"]
            .iter()
            .any(|p| prefix.eq_ignore_ascii_case(p))
}

/// The candidates among `components`, in the order given.
pub fn connector_candidates(components: &[BoardComponent]) -> Candidates<'_> {
    let marked: Vec<&BoardComponent> = components.iter().filter(|c| c.system_connector).collect();
    if !marked.is_empty() {
        return Candidates {
            rule: CandidateRule::System,
            list: marked,
        };
    }
    Candidates {
        rule: CandidateRule::Prefix,
        list: components
            .iter()
            .filter(|c| has_connector_prefix(&c.designator))
            .collect(),
    }
}

/// A stored reference with `designator` / `source_key` means `component`: the keys are equal, or – when one of the
/// two has no key – the designators are.
pub fn is_referenced_by(
    component: &BoardComponent,
    designator: &str,
    source_key: Option<&str>,
) -> bool {
    match (source_key, component.source_key.as_deref()) {
        (Some(stored), Some(own)) => stored == own,
        _ => designator == component.designator,
    }
}

/// How a stored reference was found on the board read again.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Match {
    /// By the stored source key.
    ByKey,
    /// By the stored designator (no component has the stored key, or none was stored).
    ByDesignator,
    /// Nothing matches (or several components match and none can be told apart): the reference stays as stored.
    Unresolved,
}

/// The outcome of [`resolve`] for one connector reference.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Resolved {
    pub connector: OurId,
    pub how: Match,
    /// What the reference stores after the reload: the component's designator / key / pins, or – unresolved – the
    /// stored state unchanged.
    pub state: ConnectorState,
    /// Lines for the Messages panel (designator followed, pins changed, not on the board any more).
    pub notes: Vec<String>,
}

impl Resolved {
    pub fn is_resolved(&self) -> bool {
        self.how != Match::Unresolved
    }
}

fn find<'a>(
    stored: &ConnectorRef,
    components: &'a [BoardComponent],
) -> (Match, Option<&'a BoardComponent>) {
    if let Some(key) = stored.source_key.as_deref() {
        let with_key: Vec<&BoardComponent> = components
            .iter()
            .filter(|c| c.source_key.as_deref() == Some(key))
            .collect();
        match with_key.as_slice() {
            [] => {}
            [one] => return (Match::ByKey, Some(one)),
            several => {
                // one key on several components (the file repeats it): only the stored designator can tell
                let same: Vec<&&BoardComponent> = several
                    .iter()
                    .filter(|c| c.designator == stored.designator)
                    .collect();
                return match same.as_slice() {
                    [one] => (Match::ByKey, Some(**one)),
                    _ => (Match::Unresolved, None),
                };
            }
        }
    }
    let named: Vec<&BoardComponent> = components
        .iter()
        .filter(|c| c.designator == stored.designator)
        .collect();
    match named.as_slice() {
        [one] => (Match::ByDesignator, Some(one)),
        _ => (Match::Unresolved, None),
    }
}

/// Resolves the connector references `stored` of ONE board entry (shown as `board_designator` in the notes) against
/// the components of that board as read now. One [`Resolved`] per reference, in the order given.
pub fn resolve<'a>(
    board_designator: &str,
    stored: impl IntoIterator<Item = &'a ConnectorRef>,
    components: &[BoardComponent],
) -> Vec<Resolved> {
    stored
        .into_iter()
        .map(|r| {
            let old = r.state();
            let (how, component) = find(r, components);
            let Some(component) = component else {
                return Resolved {
                    connector: r.id(),
                    how,
                    notes: vec![format!(
                        "{} on {board_designator} is not on the board any more",
                        old.designator
                    )],
                    state: old,
                };
            };
            let mut state = component.state();
            if state.source_key.is_none() {
                // a component without a key keeps the reference's key: the next reload may find it again
                state.source_key = old.source_key.clone();
            }
            let mut notes = Vec::new();
            if state.designator != old.designator {
                notes.push(format!(
                    "{} is now {} on {board_designator}",
                    old.designator, state.designator
                ));
            }
            if how == Match::ByDesignator
                && old.source_key.is_some()
                && state.source_key != old.source_key
            {
                notes.push(format!(
                    "{} on {board_designator}: matched by designator (its source key changed)",
                    state.designator
                ));
            }
            if state.pins != old.pins {
                let before: BTreeSet<&str> = old.pins.iter().map(String::as_str).collect();
                let after: BTreeSet<&str> = state.pins.iter().map(String::as_str).collect();
                notes.push(format!(
                    "{} on {board_designator}: pins changed ({} to {}; {} added, {} removed)",
                    state.designator,
                    old.pins.len(),
                    state.pins.len(),
                    after.difference(&before).count(),
                    before.difference(&after).count()
                ));
            }
            Resolved {
                connector: r.id(),
                how,
                state,
                notes,
            }
        })
        .collect()
}
