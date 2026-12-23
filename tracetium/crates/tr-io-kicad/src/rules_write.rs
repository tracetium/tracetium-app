//! Edited design rules of a KiCad project → its project file (`.kicad_pro`, JSON), R-kicad §6.6 and §8.
//!
//! The rules of such a board are a VIEW of the project file's net-class values and board constraints
//! ([`crate::rules::apply`]). Saving goes the other way in two steps:
//!
//! 1. [`plan`] compares the board's rules as they were read with the rules now and names, for every changed value,
//!    the key of the project file that holds it. Everything the file has no place for (a new rule, a deleted one,
//!    another scope, a switched-off rule, changed class members) is refused with a sentence – nothing is dropped
//!    silently.
//! 2. [`patch`] replaces only the VALUE SPANS of those keys in the file's own text: key order, indentation, line
//!    ends and every other number keep their bytes. A class that has no value of its own yet gets the key inserted
//!    where the file's sorted keys put it, in the file's own indentation.
//!
//! Numbers are written as the shortest decimal of the value in millimetres with at least one decimal place
//! (`0.35`, `1.0`) – the spelling observed in project files for values a user typed.

use crate::num::coord_to_mm;
use crate::rules::{ProjectRules, DEFAULT_CLASS};
use tr_model::rule_record::parse_length;
use tr_model::units::Coord;
use tr_model::{Board, Rule};

/// Where a value lives in the project file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Place {
    /// `net_settings.classes[index]` (the class's name beside it for messages).
    Class { index: usize, name: String },
    /// `board.design_settings.rules`.
    Board,
}

/// One value of the project file that the edited rules change.
#[derive(Debug, Clone, PartialEq)]
pub struct KeyChange {
    pub place: Place,
    /// The key as the file spells it (`clearance`, `min_track_width` …).
    pub key: String,
    /// The value the file holds now (`None`: the key is not there yet and will be inserted).
    pub old: Option<Coord>,
    pub new: Coord,
    /// The rule whose edit asked for it.
    pub rule: String,
}

impl KeyChange {
    /// `net class pwr track_width 0.5 → 0.7 mm` / `board constraint min_clearance 0.1 → 0.15 mm`.
    pub fn label(&self) -> String {
        let place = match &self.place {
            Place::Class { name, .. } => format!("net class {name}"),
            Place::Board => "board constraint".to_string(),
        };
        let old = self
            .old
            .map_or("no value".to_string(), |v| coord_to_mm(v, 6));
        format!(
            "{place} {} {old} → {} mm",
            self.key,
            coord_to_mm(self.new, 6)
        )
    }
}

/// Which record keys of the rule called `name` are views of project-file values.
fn sources(r: &ProjectRules, name: &str) -> Vec<(&'static str, Place, &'static str)> {
    let mut out = Vec::new();
    let board = |k: &'static str, f: &'static str| (k, Place::Board, f);
    for (index, c) in r.classes.iter().enumerate() {
        let class = |k: &'static str, f: &'static str| {
            (
                k,
                Place::Class {
                    index,
                    name: c.name.clone(),
                },
                f,
            )
        };
        if name == format!("Clearance_{}", c.name) {
            out.push(class("GAP", "clearance"));
        }
        if c.name == DEFAULT_CLASS && name == "Clearance_no_net" {
            out.push(class("GAP", "clearance"));
        }
        if name == format!("Width_{}", c.name) {
            out.push(class("PREFEREDWIDTH", "track_width"));
            out.push(board("MINLIMIT", "min_track_width"));
        }
        if name == format!("Vias_{}", c.name) {
            out.push(class("WIDTH", "via_diameter"));
            out.push(class("HOLEWIDTH", "via_drill"));
            out.push(board("MINWIDTH", "min_via_diameter"));
        }
        if name == format!("DiffPairs_{}", c.name) {
            out.push(class("TOPLAYER_PREFWIDTH", "diff_pair_width"));
            out.push(class("MOSTFREQGAP", "diff_pair_gap"));
        }
    }
    match name {
        "Clearance_board_minimum" => out.push(board("GAP", "min_clearance")),
        "HoleSize_board_minimum" => out.push(board("MINLIMIT", "min_through_hole_diameter")),
        "HoleToHole_board_minimum" => out.push(board("GAP", "min_hole_to_hole")),
        "BoardEdge_board_minimum" => out.push(board("GAP", "min_copper_edge_clearance")),
        "ViaAnnularRing_board_minimum" => out.push(board("MINIMUMRING", "min_via_annular_width")),
        "SolderMaskSliver_board_minimum" => {
            out.push(board("MINSOLDERMASKWIDTH", "solder_mask_min_width"))
        }
        _ => {}
    }
    out
}

/// What a changed record key that is no value of the project file is called in the refusal.
fn key_words(key: &str) -> String {
    match key.to_ascii_uppercase().as_str() {
        "NAME" => "its name".into(),
        "ENABLED" => "the Enabled switch".into(),
        "PRIORITY" => "its priority".into(),
        "COMMENT" => "its comment".into(),
        "SCOPE1EXPRESSION" | "SCOPE2EXPRESSION" => "its scope".into(),
        "NETSCOPE" | "LAYERKIND" => "its net / layer relation".into(),
        k => format!("the value {k}"),
    }
}

fn class_members(b: &Board) -> Vec<(String, Vec<String>)> {
    let name_of = |id| {
        b.nets()
            .iter()
            .find(|n| n.id == id)
            .map(|n| n.name.clone())
            .unwrap_or_default()
    };
    let mut v: Vec<(String, Vec<String>)> = b
        .net_classes()
        .iter()
        .map(|c| {
            let mut nets: Vec<String> = c.nets.iter().map(|id| name_of(*id)).collect();
            nets.sort();
            (c.name.clone(), nets)
        })
        .collect();
    v.sort();
    v
}

/// Compare the rules of `before` (the board as it was read, with the project file's rules `r` applied) with the
/// rules of `after` (the board now). `Ok(changes)` = the values to write into the project file (empty: nothing
/// changed); `Err(sentence)` = an edit the project file has no place for.
pub fn plan(r: &ProjectRules, before: &Board, after: &Board) -> Result<Vec<KeyChange>, String> {
    const NO_PLACE: &str = "a KiCad project file holds one set of values per net class and one set of board constraints";
    if class_members(before) != class_members(after) {
        return Err(
            "the net classes or their members were changed: writing class members into a KiCad project file (patterns) is not built yet"
                .into(),
        );
    }
    let own = |b: &'_ Board| -> Vec<Rule> {
        b.rules()
            .iter()
            .filter(|x| !x.is_derived())
            .cloned()
            .collect()
    };
    let (old, new) = (own(before), own(after));
    if let Some(x) = new.iter().find(|n| old.iter().all(|o| o.id != n.id)) {
        return Err(format!(
            "the new rule \"{}\" cannot be written: {NO_PLACE}",
            x.name
        ));
    }
    if let Some(x) = old.iter().find(|o| new.iter().all(|n| n.id != o.id)) {
        return Err(format!(
            "the rule \"{}\" cannot be deleted: {NO_PLACE}",
            x.name
        ));
    }
    let mut out: Vec<KeyChange> = Vec::new();
    for o in &old {
        let Some(n) = new.iter().find(|n| n.id == o.id) else {
            continue;
        };
        if n.raw == o.raw {
            continue;
        }
        if old.iter().filter(|x| x.name == o.name).count() > 1 {
            return Err(format!(
                "two rules are called \"{}\": the value's place in the project file is not known",
                o.name
            ));
        }
        let src = sources(r, &o.name);
        let get = |raw: &'_ [(String, String)], key: &str| -> Option<String> {
            raw.iter()
                .find(|(k, _)| k.eq_ignore_ascii_case(key))
                .map(|(_, v)| v.clone())
        };
        let mut keys: Vec<&str> = o.raw.iter().map(|(k, _)| k.as_str()).collect();
        for (k, _) in &n.raw {
            if !keys.iter().any(|x| x.eq_ignore_ascii_case(k)) {
                keys.push(k);
            }
        }
        for key in keys {
            let (was, is) = (get(&o.raw, key), get(&n.raw, key));
            if was == is {
                continue;
            }
            let mapped = src.iter().find(|(k, _, _)| k.eq_ignore_ascii_case(key));
            let (Some((_, place, file_key)), Some(is)) = (mapped, is.as_ref()) else {
                // the same length spelled in another unit is no change
                if let (Some(a), Some(b)) = (&was, &is) {
                    let number = |s: &str| s.ends_with("mil") || s.ends_with("mm");
                    if number(a) && number(b) && parse_length(a) == parse_length(b) {
                        continue;
                    }
                }
                return Err(format!(
                    "rule \"{}\": {} cannot be changed – {NO_PLACE}; only the values that come from the project file can be edited",
                    o.name,
                    key_words(key)
                ));
            };
            let value = parse_length(is);
            if was.as_deref().map(parse_length) == Some(value) {
                continue;
            }
            if value < 0 {
                return Err(format!(
                    "rule \"{}\": a negative value cannot be written",
                    o.name
                ));
            }
            // the model's lengths are finer than the file's use: the project file is written to the nanometre
            let value = (value + 50).div_euclid(100) * 100;
            let in_file = match place {
                Place::Class { index, .. } => r.classes.get(*index).and_then(|c| c.value(file_key)),
                Place::Board => r.constraint(file_key),
            };
            match out.iter().find(|c| c.place == *place && c.key == *file_key) {
                Some(c) if c.new != value => {
                    return Err(format!(
                        "rules \"{}\" and \"{}\" show the same value of the project file ({}) and were set to two different values",
                        c.rule,
                        o.name,
                        c.label().split(" → ").next().unwrap_or_default()
                    ));
                }
                Some(_) => {}
                None => out.push(KeyChange {
                    place: place.clone(),
                    key: file_key.to_string(),
                    old: in_file,
                    new: value,
                    rule: o.name.clone(),
                }),
            }
        }
    }
    // a value the file already holds is no change (a rule that showed a raised or inherited value was set to
    // what the file says)
    out.retain(|c| c.old != Some(c.new));
    Ok(out)
}

// ---------------------------------------------------------------------------------------------------------------
// the project file's text: value spans

pub(crate) fn skip_ws(b: &[u8], mut i: usize) -> usize {
    while i < b.len() && matches!(b[i], b' ' | b'\t' | b'\r' | b'\n') {
        i += 1;
    }
    i
}

/// `i` at the opening quote → the index after the closing quote.
fn skip_string(b: &[u8], mut i: usize) -> Result<usize, String> {
    i += 1;
    while i < b.len() {
        match b[i] {
            b'\\' => i += 2,
            b'"' => return Ok(i + 1),
            _ => i += 1,
        }
    }
    Err("a text of the project file does not end".into())
}

/// One member of an object: where its key starts, the key's raw text (between the quotes), the value's span.
pub(crate) struct Member {
    pub(crate) key_start: usize,
    pub(crate) key: String,
    pub(crate) value: (usize, usize),
}

/// What stands at `i` (after white space).
pub(crate) enum Node {
    Object { members: Vec<Member>, close: usize },
    Array { items: Vec<(usize, usize)> },
    Scalar,
}

/// Read the value that starts at `i`: its end and, one level deep, what it holds.
pub(crate) fn value(b: &[u8], i: usize, depth: usize) -> Result<(usize, Node), String> {
    if depth > 200 {
        return Err("the project file is nested too deeply".into());
    }
    let bad = || format!("the project file is not readable at byte {i}");
    match b.get(i).ok_or_else(bad)? {
        b'{' => {
            let mut members = Vec::new();
            let mut j = skip_ws(b, i + 1);
            if b.get(j) == Some(&b'}') {
                return Ok((j + 1, Node::Object { members, close: j }));
            }
            loop {
                if b.get(j) != Some(&b'"') {
                    return Err(format!("the project file is not readable at byte {j}"));
                }
                let key_end = skip_string(b, j)?;
                let key = String::from_utf8_lossy(&b[j + 1..key_end - 1]).into_owned();
                let c = skip_ws(b, key_end);
                if b.get(c) != Some(&b':') {
                    return Err(format!("the project file is not readable at byte {c}"));
                }
                let vs = skip_ws(b, c + 1);
                let (ve, _) = value(b, vs, depth + 1)?;
                members.push(Member {
                    key_start: j,
                    key,
                    value: (vs, ve),
                });
                let n = skip_ws(b, ve);
                match b.get(n) {
                    Some(b',') => j = skip_ws(b, n + 1),
                    Some(b'}') => return Ok((n + 1, Node::Object { members, close: n })),
                    _ => return Err(format!("the project file is not readable at byte {n}")),
                }
            }
        }
        b'[' => {
            let mut items = Vec::new();
            let mut j = skip_ws(b, i + 1);
            if b.get(j) == Some(&b']') {
                return Ok((j + 1, Node::Array { items }));
            }
            loop {
                let (ve, _) = value(b, j, depth + 1)?;
                items.push((j, ve));
                let n = skip_ws(b, ve);
                match b.get(n) {
                    Some(b',') => j = skip_ws(b, n + 1),
                    Some(b']') => return Ok((n + 1, Node::Array { items })),
                    _ => return Err(format!("the project file is not readable at byte {n}")),
                }
            }
        }
        b'"' => Ok((skip_string(b, i)?, Node::Scalar)),
        _ => {
            let mut j = i;
            while j < b.len() && !matches!(b[j], b',' | b'}' | b']' | b' ' | b'\t' | b'\r' | b'\n')
            {
                j += 1;
            }
            if j == i {
                return Err(bad());
            }
            Ok((j, Node::Scalar))
        }
    }
}

pub(crate) enum Seg<'a> {
    Key(&'a str),
    Index(usize),
}

/// The members of the object at `path` (from the root) and the index of its closing brace.
pub(crate) fn object_at(b: &[u8], path: &[Seg]) -> Result<(Vec<Member>, usize), String> {
    let mut at = skip_ws(
        b,
        if b.starts_with(&[0xEF, 0xBB, 0xBF]) {
            3
        } else {
            0
        },
    );
    let mut walked = String::new();
    for seg in path {
        let (_, node) = value(b, at, 0)?;
        at = match (seg, node) {
            (Seg::Key(k), Node::Object { members, .. }) => {
                walked.push_str(&format!(".{k}"));
                members
                    .iter()
                    .find(|m| m.key == *k)
                    .map(|m| m.value.0)
                    .ok_or_else(|| format!("the project file has no {}", &walked[1..]))?
            }
            (Seg::Index(i), Node::Array { items }) => {
                walked.push_str(&format!("[{i}]"));
                items
                    .get(*i)
                    .map(|s| s.0)
                    .ok_or_else(|| format!("the project file has no {}", &walked[1..]))?
            }
            _ => {
                return Err(format!(
                    "the project file's {} is not what it was when the project was opened",
                    walked.trim_start_matches('.')
                ))
            }
        };
    }
    match value(b, at, 0)?.1 {
        Node::Object { members, close } => Ok((members, close)),
        _ => Err(format!(
            "the project file's {} is no object",
            walked.trim_start_matches('.')
        )),
    }
}

/// A length as the project file spells a typed value: shortest decimal millimetres, at least one decimal place.
pub fn number_text(c: Coord) -> String {
    let s = coord_to_mm(c, 6);
    if s.contains('.') {
        s
    } else {
        format!("{s}.0")
    }
}

/// Write `changes` into the project file's text. Only the value spans of the named keys change; a key that is
/// not there yet is inserted in the object's sorted key order with the neighbours' indentation and line end.
pub fn patch(text: &str, changes: &[KeyChange]) -> Result<String, String> {
    // (start, end, replacement); applied from the back so that earlier spans keep their place
    let mut edits: Vec<(usize, usize, String)> = Vec::new();
    let b = text.as_bytes();
    for c in changes {
        let path: Vec<Seg> = match &c.place {
            Place::Class { index, .. } => vec![
                Seg::Key("net_settings"),
                Seg::Key("classes"),
                Seg::Index(*index),
            ],
            Place::Board => vec![
                Seg::Key("board"),
                Seg::Key("design_settings"),
                Seg::Key("rules"),
            ],
        };
        let (members, close) = object_at(b, &path)?;
        if let Place::Class { name, .. } = &c.place {
            // the class at this index must still be the one the rule was made from
            let is = members
                .iter()
                .find(|m| m.key == "name")
                .map(|m| &text[m.value.0..m.value.1]);
            let want = serde_json::Value::String(name.clone()).to_string();
            if is.is_some_and(|t| t != want) || (is.is_none() && name != DEFAULT_CLASS) {
                return Err(format!(
                    "the project file's net class {name} is not where it was when the project was opened"
                ));
            }
        }
        let new = number_text(c.new);
        if let Some(m) = members.iter().find(|m| m.key == c.key) {
            edits.push((m.value.0, m.value.1, new));
            continue;
        }
        // insert: before the first key that sorts after it, else after the last member. A member that stands
        // alone on its line gives the new one a line of its own with the same indentation; else one space
        let lead_of = |m: &Member| -> Option<&str> {
            let line = text[..m.key_start].rfind('\n').map_or(0, |p| p + 1);
            let lead = &text[line..m.key_start];
            (line > 0 && lead.trim().is_empty()).then_some(lead)
        };
        let nl = if text.contains("\r\n") { "\r\n" } else { "\n" };
        match members.iter().find(|m| m.key.as_str() > c.key.as_str()) {
            Some(next) => {
                let sep = lead_of(next).map_or(" ".to_string(), |l| format!("{nl}{l}"));
                edits.push((
                    next.key_start,
                    next.key_start,
                    format!("\"{}\": {new},{sep}", c.key),
                ));
            }
            None => match members.last() {
                Some(last) => {
                    let sep = lead_of(last).map_or(" ".to_string(), |l| format!("{nl}{l}"));
                    edits.push((
                        last.value.1,
                        last.value.1,
                        format!(",{sep}\"{}\": {new}", c.key),
                    ));
                }
                None => edits.push((close, close, format!("\"{}\": {new}", c.key))),
            },
        }
    }
    let mut spans: Vec<(usize, usize)> = edits
        .iter()
        .map(|e| (e.0, e.1))
        .filter(|e| e.0 < e.1)
        .collect();
    spans.sort_unstable();
    if spans.windows(2).any(|w| w[1].0 < w[0].1 || w[0] == w[1]) {
        return Err("two changes name the same value of the project file".into());
    }
    // equal insertion points: the key that sorts first must end up first in the text
    edits.sort_by(|a, b| (b.0, b.1).cmp(&(a.0, a.1)).then_with(|| b.2.cmp(&a.2)));
    let mut out = text.to_string();
    for (s, e, t) in edits {
        out.replace_range(s..e, &t);
    }
    // the written text must read back as the values that were asked for – else nothing is handed out
    let back = crate::rules::read_project_rules(&out)
        .map_err(|e| format!("the changed project file would not be readable ({e})"))?;
    for c in changes {
        let is = match &c.place {
            Place::Class { index, .. } => back.classes.get(*index).and_then(|k| k.value(&c.key)),
            Place::Board => back.constraint(&c.key),
        };
        if is != Some(c.new) {
            return Err(format!(
                "the changed project file would not hold {}",
                c.label()
            ));
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rules::{apply, read_project_rules};
    use tr_model::units::mm;
    use tr_model::BoardBuilder;

    const PRO: &str = "{\n  \"board\": {\n    \"design_settings\": {\n      \"rules\": {\n        \"allow_microvias\": false,\n        \"min_clearance\": 0.09999999999999999,\n        \"min_copper_edge_clearance\": 0.5,\n        \"min_through_hole_diameter\": 0.3,\n        \"min_track_width\": 0.19999999999999998,\n        \"min_via_diameter\": 0.5\n      }\n    }\n  },\n  \"net_settings\": {\n    \"classes\": [\n      {\n        \"bus_width\": 12,\n        \"clearance\": 0.2,\n        \"diff_pair_gap\": 0.25,\n        \"diff_pair_width\": 0.2,\n        \"name\": \"Default\",\n        \"track_width\": 0.25,\n        \"via_diameter\": 0.8,\n        \"via_drill\": 0.4,\n        \"wire_width\": 6\n      },\n      {\n        \"clearance\": 0.4,\n        \"name\": \"pwr\",\n        \"track_width\": 0.5,\n        \"via_diameter\": 1.0,\n        \"via_drill\": 0.6\n      },\n      {\n        \"name\": \"bare\"\n      }\n    ],\n    \"netclass_patterns\": [\n      {\n        \"netclass\": \"pwr\",\n        \"pattern\": \"+5V\"\n      },\n      {\n        \"netclass\": \"bare\",\n        \"pattern\": \"B?\"\n      }\n    ]\n  }\n}\n";

    fn boards() -> (ProjectRules, Board) {
        let mut b = BoardBuilder::new(2, mm(1.6));
        for n in ["GND", "+5V", "B1", "SIG"] {
            b.net(n);
        }
        let r = read_project_rules(PRO).unwrap();
        let (board, _) = apply(b.build(), &r);
        (r, board)
    }

    /// The board with one record key of the rule called `name` set.
    fn edited(board: &Board, name: &str, key: &str, value: &str) -> Board {
        let id = board
            .rules()
            .iter()
            .find(|r| r.name == name && !r.is_derived())
            .unwrap_or_else(|| panic!("no rule {name}"))
            .id;
        let mut b = BoardBuilder::from_board(board.clone());
        assert!(b.set_rule_param(id, key, value), "{name} {key}");
        b.build()
    }

    fn changed_lines(a: &str, b: &str) -> Vec<(String, String)> {
        assert_eq!(a.lines().count(), b.lines().count());
        a.lines()
            .zip(b.lines())
            .filter(|(x, y)| x != y)
            .map(|(x, y)| (x.trim().to_string(), y.trim().to_string()))
            .collect()
    }

    #[test]
    fn an_unedited_board_changes_nothing() {
        let (r, board) = boards();
        assert_eq!(plan(&r, &board, &board), Ok(vec![]));
        assert_eq!(patch(PRO, &[]).unwrap(), PRO);
    }

    #[test]
    fn a_class_value_is_one_value_span() {
        let (r, board) = boards();
        let after = edited(&board, "Clearance_pwr", "GAP", "0.45mm");
        let plan1 = plan(&r, &board, &after).unwrap();
        assert_eq!(plan1.len(), 1);
        assert_eq!(plan1[0].label(), "net class pwr clearance 0.4 → 0.45 mm");
        let out = patch(PRO, &plan1).unwrap();
        assert_eq!(
            changed_lines(PRO, &out),
            [(
                "\"clearance\": 0.4,".to_string(),
                "\"clearance\": 0.45,".to_string()
            )]
        );
        // the odd spellings of untouched numbers stay
        assert!(out.contains("0.09999999999999999") && out.contains("0.19999999999999998"));
        // the same value given in mil units
        let after = edited(&board, "Width_pwr", "PREFEREDWIDTH", "30mil");
        let p = plan(&r, &board, &after).unwrap();
        assert_eq!(p[0].label(), "net class pwr track_width 0.5 → 0.762 mm");
        let out = patch(PRO, &p).unwrap();
        assert_eq!(
            changed_lines(PRO, &out),
            [(
                "\"track_width\": 0.5,".to_string(),
                "\"track_width\": 0.762,".to_string()
            )]
        );
    }

    #[test]
    fn board_constraints_and_whole_numbers() {
        let (r, board) = boards();
        let a = edited(&board, "Clearance_board_minimum", "GAP", "0.15mm");
        let a = edited(&a, "Vias_pwr", "WIDTH", "2mm");
        let a = edited(&a, "Width_Default", "MINLIMIT", "0.1mm");
        let p = plan(&r, &board, &a).unwrap();
        let labels: Vec<String> = p.iter().map(|c| c.label()).collect();
        assert_eq!(
            labels,
            [
                "board constraint min_clearance 0.1 → 0.15 mm",
                "board constraint min_track_width 0.2 → 0.1 mm",
                "net class pwr via_diameter 1 → 2 mm",
            ]
        );
        let out = patch(PRO, &p).unwrap();
        assert_eq!(
            changed_lines(PRO, &out),
            [
                (
                    "\"min_clearance\": 0.09999999999999999,".to_string(),
                    "\"min_clearance\": 0.15,".to_string()
                ),
                (
                    "\"min_track_width\": 0.19999999999999998,".to_string(),
                    "\"min_track_width\": 0.1,".to_string()
                ),
                (
                    "\"via_diameter\": 1.0,".to_string(),
                    "\"via_diameter\": 2.0,".to_string()
                ),
            ]
        );
    }

    #[test]
    fn copper_without_a_net_and_the_default_class_are_one_value() {
        let (r, board) = boards();
        let a = edited(&board, "Clearance_no_net", "GAP", "0.3mm");
        let p = plan(&r, &board, &a).unwrap();
        assert_eq!(p[0].label(), "net class Default clearance 0.2 → 0.3 mm");
        // both set to the same value: one change; to two values: refused
        let same = edited(&a, "Clearance_Default", "GAP", "0.3mm");
        assert_eq!(plan(&r, &board, &same).unwrap().len(), 1);
        let two = edited(&a, "Clearance_Default", "GAP", "0.35mm");
        let e = plan(&r, &board, &two).unwrap_err();
        assert!(e.contains("two different values"), "{e}");
    }

    #[test]
    fn a_class_without_the_key_gets_it_inserted_in_sorted_order() {
        let (r, board) = boards();
        // the class "bare" shows the default class's clearance; its own value is a new key in front of "name"
        let a = edited(&board, "Clearance_bare", "GAP", "0.6mm");
        let p = plan(&r, &board, &a).unwrap();
        assert_eq!(p[0].label(), "net class bare clearance no value → 0.6 mm");
        let out = patch(PRO, &p).unwrap();
        assert!(
            out.contains(
                "      {\n        \"clearance\": 0.6,\n        \"name\": \"bare\"\n      }"
            ),
            "{out}"
        );
        assert_eq!(out.lines().count(), PRO.lines().count() + 1);
        // a key that sorts after every other one goes behind the last member; CR LF files keep their line ends
        let crlf = PRO.replace('\n', "\r\n");
        let c = KeyChange {
            place: Place::Class {
                index: 2,
                name: "bare".into(),
            },
            key: "track_width".into(),
            old: None,
            new: mm(0.3),
            rule: "x".into(),
        };
        let out = patch(&crlf, std::slice::from_ref(&c)).unwrap();
        assert!(
            out.contains("\"name\": \"bare\",\r\n        \"track_width\": 0.3\r\n      }"),
            "{out}"
        );
        assert!(!out.replace("\r\n", "").contains('\n'));
        // a file written on one line
        let flat = r#"{"board":{"design_settings":{"rules":{"min_clearance":0.1}}},"net_settings":{"classes":[{"name":"Default","clearance":0.2}]}}"#;
        let c = KeyChange {
            place: Place::Board,
            key: "min_track_width".into(),
            old: None,
            new: mm(0.2),
            rule: "x".into(),
        };
        let out = patch(flat, &[c]).unwrap();
        assert!(
            out.contains(r#""rules":{"min_clearance":0.1, "min_track_width": 0.2}"#),
            "{out}"
        );
    }

    #[test]
    fn what_the_file_has_no_place_for_is_refused() {
        let (r, board) = boards();
        for (rule, key, value, word) in [
            ("Clearance_pwr", "ENABLED", "FALSE", "Enabled switch"),
            ("Clearance_pwr", "SCOPE1EXPRESSION", "All", "its scope"),
            ("Width_pwr", "MAXLIMIT", "1mm", "the value MAXLIMIT"),
            ("Clearance_no_net_pair", "GAP", "0.1mm", "the value GAP"),
            ("Clearance_pwr", "NAME", "x", "its name"),
        ] {
            let e = plan(&r, &board, &edited(&board, rule, key, value)).unwrap_err();
            assert!(e.contains(word), "{e}");
        }
        // a new rule, a deleted rule
        let mut b = BoardBuilder::from_board(board.clone());
        let id = board.rules().iter().nth(1).unwrap().id;
        b.remove_rule(id);
        assert!(plan(&r, &board, &b.build())
            .unwrap_err()
            .contains("cannot be deleted"));
        let mut b = BoardBuilder::from_board(board.clone());
        b.add_rule_record(None, board.rules().iter().nth(1).unwrap().raw.clone());
        assert!(plan(&r, &board, &b.build())
            .unwrap_err()
            .contains("the new rule"));
        // a new net class
        let mut b = BoardBuilder::from_board(board.clone());
        b.add_net_class("more", vec![]);
        assert!(plan(&r, &board, &b.build())
            .unwrap_err()
            .contains("net classes"));
        // a value set back to what the file holds is no change
        let a = edited(&board, "Clearance_pwr", "GAP", "0.400000mm");
        assert_eq!(plan(&r, &board, &a), Ok(vec![]));
    }

    #[test]
    fn a_file_that_changed_shape_is_not_patched() {
        let c = KeyChange {
            place: Place::Class {
                index: 1,
                name: "pwr".into(),
            },
            key: "clearance".into(),
            old: Some(mm(0.4)),
            new: mm(0.5),
            rule: "x".into(),
        };
        // the class moved
        let moved = PRO.replace("\"name\": \"pwr\"", "\"name\": \"other\"");
        assert!(patch(&moved, std::slice::from_ref(&c))
            .unwrap_err()
            .contains("not where it was"));
        assert!(patch("{}", std::slice::from_ref(&c))
            .unwrap_err()
            .contains("has no net_settings"));
        assert!(patch("{\"net_settings\": [", &[c]).is_err());
        assert_eq!(number_text(mm(1.0)), "1.0");
        assert_eq!(number_text(mm(0.127)), "0.127");
    }
}
