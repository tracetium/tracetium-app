//! The board as the file can hold it (QUEUE Q-281): what the writer plans, writes and checks against.
//!
//! The file stores lengths in steps of 1e-4 mil, so 0.15 mm has no exact value there. Free tracks are put on that grid
//! before anything is planned, and a clearance rule made without a record gets one. The board of the caller stays as
//! it is. Everything else keeps its value, so the writer still refuses it when the file cannot hold it.
//!
//! Licence: MIT OR Apache-2.0.

use tr_model::rule_record::{bool_text, length_text, set_key};
use tr_model::units::{from_refeda, to_refeda};
use tr_model::{Board, BoardBuilder, Coord, NetScope, Point, Rule, RuleKind, Scope};

/// `v` on the file grid; an error when the 32-bit integer of the file cannot hold it.
fn snap(v: Coord) -> crate::Result<Coord> {
    i32::try_from(to_refeda(v))
        .map(|steps| from_refeda(steps.into()))
        .map_err(|_| crate::Error::Format("coordinate out of the file's range".into()))
}

fn snap_point(p: Point) -> crate::Result<Point> {
    Ok(Point::new(snap(p.x)?, snap(p.y)?))
}

/// `edited` with its free tracks on the file grid and a record for every new clearance rule (also to the board edge); `None` = already so.
/// Tracks of a component move with it and are not touched. A rule without a record that cannot be written is an error:
/// leaving it out silently would change the result of the design rule check after reopening.
pub(crate) fn file_form(edited: &Board, orig: &Board) -> crate::Result<Option<Board>> {
    let mut tracks = Vec::new();
    for t in edited.tracks().iter().filter(|t| t.component.is_none()) {
        let new = (snap_point(t.start)?, snap_point(t.end)?, snap(t.width)?);
        if new != (t.start, t.end, t.width) {
            tracks.push((t.id, new));
        }
    }
    let rules = edited
        .rules()
        .iter()
        .filter(|r| r.raw.is_empty() && !r.is_derived())
        .map(|r| Ok((r.id, clearance_record(r, orig.rules().get(r.id))?)))
        .collect::<crate::Result<Vec<_>>>()?;
    if tracks.is_empty() && rules.is_empty() {
        return Ok(None);
    }
    let mut b = BoardBuilder::from_board(edited.clone());
    for (id, (start, end, width)) in tracks {
        if let Some(t) = b.track_mut(id) {
            (t.start, t.end, t.width) = (start, end, width);
        }
    }
    for (id, record) in rules {
        b.set_rule_record(id, record);
    }
    Ok(Some(b.build()))
}

/// The record of a clearance or board outline clearance rule made without one: the measured record of a new rule with the values of `r`.
/// `saved` = the same rule in the file when the board was saved before; it lends its unique id.
fn clearance_record(r: &Rule, saved: Option<&Rule>) -> crate::Result<Vec<(String, String)>> {
    let refuse = |why: &str| {
        Err(crate::Error::NotWritable(format!(
            "rule \"{}\": it has no file record and {why} – the board is not saved",
            r.name
        )))
    };
    let (gap, ordinal) = match r.kind {
        RuleKind::Clearance { gap } => (gap, 0),
        RuleKind::BoardOutlineClearance { gap } => (gap, 63),
        _ => return refuse("only a clearance rule can get a new one"),
    };
    if (&r.scope1, &r.scope2) != (&Scope::All, &Scope::All) {
        return refuse("a new one is known only for the scope All");
    }
    if !matches!(r.net_scope, NetScope::Unspecified | NetScope::DifferentNets) {
        return refuse("a new one is known only for different nets");
    }
    if gap < 0 || snap(gap).is_err() {
        return refuse("its gap is out of the range of the file");
    }
    let Some(text) = tr_model::rule_factory::factory_record(ordinal) else {
        return refuse("the record of a new clearance rule is missing");
    };
    let mut record: Vec<(String, String)> = text
        .split('|')
        .filter_map(|kv| kv.split_once('='))
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect();
    let uid = saved
        .filter(|_| r.unique_id.is_empty())
        .map_or(&r.unique_id, |s| &s.unique_id);
    let gap = length_text(gap);
    for (key, value) in [
        ("NAME", r.name.as_str()),
        ("ENABLED", bool_text(r.enabled)),
        ("PRIORITY", &r.priority.to_string()),
        ("COMMENT", &r.comment),
        ("UNIQUEID", uid),
        ("GAP", &gap),
        ("GENERICCLEARANCE", &gap),
    ] {
        set_key(&mut record, key, value);
    }
    Ok(record)
}
