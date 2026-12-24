//! Where the board writer puts the records of new design rules in `Rules6` (QUEUE Q-303).
//!
//! Licence: MIT OR Apache-2.0.

use tr_model::{Board, Rule, RuleId};

/// The file rules of a board (no extra view rules, no rules without a record) by id.
pub(crate) fn file_rules(b: &Board) -> impl Iterator<Item = &Rule> {
    b.rules()
        .iter()
        .filter(|r| !r.is_derived() && !r.raw.is_empty())
}

/// The rules `edited` has and the file does not, as (records in front of the file's, records behind them).
///
/// Front (measured, Q-303): a rule or room Update PCB added goes to the very start of the stream, the last added
/// first. Its priority is above the file's rules of its kind; one that is not (moved by hand before saving – not
/// measured) and a rule made in the rules editor (not measured either) are appended.
pub(crate) fn added_rules<'a>(
    edited: &'a Board,
    map: &crate::pcbdoc::SourceMap,
) -> (Vec<&'a Rule>, Vec<&'a Rule>) {
    let in_file: std::collections::HashSet<RuleId> = map.rules.iter().copied().collect();
    let added = file_rules(edited).filter(|r| !in_file.contains(&r.id));
    let (mut front, back): (Vec<_>, Vec<_>) = added.partition(|r| {
        let from_schematic = r
            .param("DEFINEDBYLOGICALDOCUMENT")
            .is_some_and(|v| v.eq_ignore_ascii_case("TRUE"));
        let room = r
            .param("RULEKIND")
            .is_some_and(|v| v.eq_ignore_ascii_case("RoomDefinition"));
        (from_schematic || room)
            && file_rules(edited)
                .filter(|x| in_file.contains(&x.id) && x.rule_type() == r.rule_type())
                .all(|x| r.priority < x.priority)
    });
    front.sort_by_key(|r| std::cmp::Reverse(r.id.0));
    (by_priority(front), by_priority(back))
}

/// The same records, those of one kind in the order of their priority: every measured board has it so. The places a
/// kind takes among the others stay.
fn by_priority(rules: Vec<&Rule>) -> Vec<&Rule> {
    let mut left: Vec<Option<&Rule>> = rules.iter().copied().map(Some).collect();
    rules
        .iter()
        .filter_map(|place| {
            let kind = place.rule_type();
            left.iter_mut()
                .filter(|r| r.is_some_and(|r| r.rule_type() == kind))
                .min_by_key(|r| r.map(|r| r.priority))?
                .take()
        })
        .collect()
}
