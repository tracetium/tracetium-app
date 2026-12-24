//! Lengths of a rule record that cannot be used (QUEUE Q-250). Such a value reads as 0 and stays in the record as it
//! is stored, so the reader of the file says it.

use crate::rule_fields::{fields, layer_columns, prefixes, read_clearance_pair, FieldKind};
use crate::rule_record::{read_length, Rec};
use crate::rule_types::RuleType;

/// The general clearance keys; the editor shows them in its clearance form, so [`fields`] does not list them.
const CLEARANCE_KEYS: [&str; 2] = ["GAP", "GENERICCLEARANCE"];

/// Does `key` hold a length in a rule of the type `ty`?
fn is_length_key(ty: &RuleType, key: &str) -> bool {
    let own = |k: &str| {
        fields(ty)
            .iter()
            .any(|f| f.kind == FieldKind::Length && f.key.eq_ignore_ascii_case(k))
    };
    let clearance = matches!(ty, RuleType::Clearance | RuleType::BoardOutlineClearance);
    own(key)
        || (clearance && CLEARANCE_KEYS.iter().any(|k| k.eq_ignore_ascii_case(key)))
        || key.split_once('.').is_some_and(|(prefix, k)| {
            own(k)
                && prefixes(ty)
                    .iter()
                    .any(|(p, _)| p.eq_ignore_ascii_case(prefix))
        })
        || key.rsplit_once('_').is_some_and(|(layer, suffix)| {
            !layer.is_empty()
                && layer_columns(ty)
                    .iter()
                    .any(|(s, _)| s.eq_ignore_ascii_case(suffix))
        })
}

/// A text of the file for a message: without control characters, cut when it is long.
fn shown(text: &str) -> String {
    const SHOWN: usize = 40;
    let mut plain = text.trim().chars().filter(|c| !c.is_control());
    let mut out: String = plain.by_ref().take(SHOWN).collect();
    if plain.next().is_some() {
        out.push('…');
    }
    out
}

/// `a, b, c and 4 more`
fn listed(all: &[String]) -> String {
    const SAID: usize = 4;
    let mut text = all[..all.len().min(SAID)].join(", ");
    if all.len() > SAID {
        text.push_str(&format!(" and {} more", all.len() - SAID));
    }
    text
}

/// One sentence each for the lengths of the record that read as 0 because they are no number or beyond what a file can
/// hold, and for the object pairs of a clearance rule that are left out for it. A key without a value is no damage.
pub fn unusable_lengths(raw: &[(String, String)]) -> Vec<String> {
    let p = Rec(raw);
    let ty = RuleType::from_kind(p.get("RULEKIND").unwrap_or(""));
    let zero: Vec<String> = raw
        .iter()
        .enumerate()
        .filter(|(i, (k, v))| {
            !v.trim().is_empty()
                && read_length(v).is_none()
                && is_length_key(&ty, k)
                // only the first of equal keys is read
                && !raw[..*i].iter().any(|(e, _)| e.eq_ignore_ascii_case(k))
        })
        .map(|(_, (k, v))| format!("{} \"{}\"", shown(k), shown(v)))
        .collect();
    let pairs: Vec<String> = p
        .get("OBJECTCLEARANCES")
        .filter(|_| ty == RuleType::Clearance)
        .into_iter()
        .flat_map(|v| v.split(';'))
        .filter(|e| !e.trim().is_empty() && read_clearance_pair(e).is_none())
        .map(|e| format!("\"{}\"", shown(&e.replace("ClearanceObj_", ""))))
        .collect();
    let name = shown(p.get("NAME").unwrap_or(""));
    let mut out = Vec::new();
    if !zero.is_empty() {
        let list = listed(&zero);
        out.push(format!(
            "rule {name}: not a usable length, read as 0: {list}"
        ));
    }
    if !pairs.is_empty() {
        let list = listed(&pairs);
        out.push(format!(
            "rule {name}: not a usable object clearance, the general clearance is used: {list}"
        ));
    }
    out
}
