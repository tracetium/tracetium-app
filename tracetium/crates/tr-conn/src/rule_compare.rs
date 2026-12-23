//! Differences of directive rules and sheet rooms that Update PCB makes no row for (QUEUE Q-303): a rule both sides
//! have with other values, a rule whose directive is gone, a room of a sheet that asks for none. Read by
//! [`crate::compare::compare`]; a rule or room the board does not have yet is a row of [`crate::sync::diff`].
//!
//! Measured in the reference tool: the three cases are listed as "Changed Rule" (both sides filled), "Extra Rules" and
//! "Extra Room Definitions" (board side filled); a rule is the same one when its `UNIQUEID` is the rule parameter's; a
//! `_1` behind the name of the second of two equally named rules is no difference.
//!
//! OUR choices (not measured): which keys are compared – the ones the directive carries and the scope; a length or a
//! number written in another way (`8.0mil` / `8mil`) is the same value. What Update PCB would do about these three
//! differences is not measured either, so there is no board row for them.
//!
//! Licence: MIT OR Apache-2.0.

use crate::classes::{ClassOrigin, DirectiveRule};
use crate::sync::{is_room, schematic_uid};
use crate::Netlist;
use std::collections::{HashMap, HashSet};
use tr_model::{Board, Rule};

/// A rule both sides have, with other values.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ChangedRule {
    /// Index into [`Netlist::rules`].
    pub rule: usize,
    /// `<name>: KEY=value, …` of each side – the keys that differ.
    pub design: String,
    pub board: String,
}

/// A value as it is compared: a length in the file's resolution, a plain number, else the text.
fn value(v: &str) -> String {
    let t = v.trim();
    let low = t.to_ascii_lowercase();
    let number = |s: &str| s.trim().parse::<f64>().ok().filter(|x| x.is_finite());
    for unit in ["mil", "mm"] {
        if low.strip_suffix(unit).and_then(number).is_some() {
            return tr_model::rule_record::length_text(tr_model::rule_record::parse_length(&low));
        }
    }
    match number(t) {
        // + 0.0: -0 and 0 are one number
        Some(x) => (x + 0.0).to_string(),
        None => t.to_string(),
    }
}

/// Is `board` the name `sheet` as Update PCB writes it: the same, or with the `_<n>` of an equally named rule?
fn same_name(sheet: &str, board: &str) -> bool {
    let (sheet, board) = (sheet.trim(), board.trim());
    board.strip_prefix(sheet).is_some_and(|rest| {
        rest.is_empty()
            || rest
                .strip_prefix('_')
                .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
    })
}

/// Keys of a rule text that are no values of the rule: the editor's unit, the union number and the keys Update PCB
/// sets itself ([`crate::sync::directive_rule_record`]; the scope is compared apart).
const NOT_COMPARED: [&str; 6] = [
    "UNIT",
    "UNIONINDEX",
    "SCOPE1EXPRESSION",
    "PRIORITY",
    "UNIQUEID",
    "DEFINEDBYLOGICALDOCUMENT",
];

/// The keys in which the board's rule differs from the directive's: (key, sheet value, board value).
fn changed_keys(r: &DirectiveRule, b: &Rule) -> Vec<(String, String, String)> {
    let mut out = Vec::new();
    let mut check = |k: &str, sheet: &str, same: &dyn Fn(&str) -> bool| {
        let have = b.param(k).unwrap_or("");
        if !same(have) {
            out.push((
                k.to_string(),
                sheet.trim().to_string(),
                have.trim().to_string(),
            ));
        }
    };
    let scope = r.scope();
    check("SCOPE1EXPRESSION", &scope, &|have| have.trim() == scope);
    for (k, v) in &r.keys {
        if NOT_COMPARED.iter().any(|x| k.eq_ignore_ascii_case(x)) {
            continue;
        }
        if k.eq_ignore_ascii_case("NAME") {
            check(k, v, &|have| same_name(v, have));
        } else {
            check(k, v, &|have| value(v) == value(have));
        }
    }
    out
}

/// Rules of directives the board has under their `UNIQUEID`, with other values.
pub(crate) fn changed_rules(design: &Netlist, board: &Board) -> Vec<ChangedRule> {
    let on_board: HashMap<String, &Rule> = board
        .rules()
        .iter()
        .filter_map(|b| Some((schematic_uid(b)?, b)))
        .collect();
    let mut seen: HashSet<String> = HashSet::new();
    let mut out = Vec::new();
    for (i, r) in design.rules.iter().enumerate() {
        let uid = r.unique_id.to_ascii_uppercase();
        let Some(b) = on_board.get(&uid) else {
            continue;
        };
        if !seen.insert(uid) {
            continue;
        }
        let keys = changed_keys(r, b);
        if keys.is_empty() {
            continue;
        }
        let side = |name: &str, f: &dyn Fn(&(String, String, String)) -> String| {
            let list: Vec<String> = keys.iter().map(|k| format!("{}={}", k.0, f(k))).collect();
            format!("{name}: {}", list.join(", "))
        };
        out.push(ChangedRule {
            rule: i,
            design: side(r.name(), &|k| k.1.clone()),
            board: side(&b.name, &|k| k.2.clone()),
        });
    }
    out
}

/// Rules of the board that a schematic defined and no directive carries any more, as text. Empty when the design was
/// made without reading its directives; a rule parameter whose board form is not known ([`Netlist::rules_left_out`])
/// is still on the sheet, so its board rules are not named.
pub(crate) fn extra_rules(design: &Netlist, board: &Board) -> Vec<String> {
    if !design.rules_read {
        return Vec::new();
    }
    let known: HashSet<String> = design
        .rules
        .iter()
        .map(|r| r.unique_id.to_ascii_uppercase())
        .collect();
    let left_out: Vec<String> = design
        .rules_left_out
        .iter()
        .filter(|u| !u.is_empty())
        .map(|u| u.to_ascii_uppercase())
        .collect();
    let kept = |uid: &str| {
        left_out.iter().any(|u| {
            uid.strip_prefix(u.as_str())
                .is_some_and(|rest| rest.is_empty() || rest.starts_with('-'))
        })
    };
    board
        .rules()
        .iter()
        .filter(|b| schematic_uid(b).is_some_and(|u| !known.contains(&u) && !kept(&u)))
        .map(scoped)
        .collect()
}

/// Rooms of the board that hold a sheet's component class although the sheet asks for no room, as text. Only a scope
/// that names a sheet class of the design counts: nothing in a room's record says that a schematic made it.
pub(crate) fn extra_rooms(design: &Netlist, board: &Board) -> Vec<String> {
    let classes: Vec<String> = design
        .classes
        .component_classes
        .iter()
        .filter(|c| c.origin == ClassOrigin::Sheet && !design.rooms.contains(&c.name))
        .map(|c| crate::sync::room_scope(&c.name))
        .collect();
    board
        .rules()
        .iter()
        .filter(|b| {
            is_room(b)
                && b.param("SCOPE1EXPRESSION")
                    .is_some_and(|s| classes.iter().any(|c| s.trim().eq_ignore_ascii_case(c)))
        })
        .map(|b| format!("Room {}", scoped(b)))
        .collect()
}

/// `<name> (Scope=<query>)` – the form of the Add rows.
fn scoped(b: &Rule) -> String {
    format!(
        "{} (Scope={})",
        b.name,
        b.param("SCOPE1EXPRESSION").unwrap_or("").trim()
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_length_or_number_written_in_another_way_is_the_same_value() {
        for (a, b) in [
            ("8mil", "8.0mil"),
            ("0.2mm", "7.874mil"),
            ("25MIL", "25mil"),
            ("4", "4.0"),
            (" ", ""),
        ] {
            assert_eq!(value(a), value(b), "{a} / {b}");
        }
        for (a, b) in [("25mil", "30mil"), ("TRUE", "FALSE"), ("8", "8mil")] {
            assert_ne!(value(a), value(b), "{a} / {b}");
        }
    }

    #[test]
    fn only_a_number_behind_the_name_is_the_same_name() {
        assert!(same_name("Width", "Width") && same_name("Width", "Width_1"));
        for other in ["Width_", "Width_a", "Width1", "width", "Wid"] {
            assert!(!same_name("Width", other), "{other}");
        }
    }
}
