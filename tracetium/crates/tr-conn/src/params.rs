//! Component parameters from the schematic to the board (QUEUE Q-054 phase 6): which parameters of a schematic
//! component go to the board, when two lists are taken for equal, and the list a board component gets.
//!
//! The rule is our own reading of unchanged projects (counts only; 557 matched components, 10 572 parameters equal
//! by name and text); the text compare of numbers is measured in RefEDA (N-094), the other points are UNVERIFIED:
//! * `Comment` is never in a board component's list – it is the component's comment string, not a parameter;
//! * names compare without regard to case and the board keeps its own spelling;
//! * the order of the two lists is never the same and means nothing;
//! * a text `*` on the sheet is an empty text on the board (the reference tool shows `*` for an empty value), and
//!   an empty text is the same as no parameter at all;
//! * an inline special string is stored in another notation on the board (the sheet has `=`, the board `{` `}`):
//!   texts that are equal without `=`, `{` and `}` are equal, and such a board text is never rewritten;
//! * a text is compared as text, numbers too – no numeric rule: `1.50` / `1.5`, `1,5` / `1.5`, `0603` / `603`,
//!   `1.50k` / `1.5k` are each a change and the board gets the sheet text (measured in RefEDA, N-094 answer B).
//!
//! Pure: no file access, no UI. Licence: MIT OR Apache-2.0.

/// The parameter a board keeps as the component's comment string.
const COMMENT: &str = "Comment";

/// The text a board stores for a sheet text.
fn board_text(sheet: &str) -> &str {
    if sheet == "*" {
        ""
    } else {
        sheet
    }
}

fn without_marks(s: &str) -> impl Iterator<Item = char> + '_ {
    s.chars().filter(|c| !matches!(c, '=' | '{' | '}'))
}

/// Are a sheet text and a board text the same value?
pub fn same_text(sheet: &str, board: &str) -> bool {
    let sheet = board_text(sheet);
    sheet == board || without_marks(sheet).eq(without_marks(board))
}

/// The parameters of a schematic component that go to the board, in sheet order: without `Comment`, without
/// nameless parameters, the first of a name listed twice, `*` as an empty text.
pub fn transferred(sheet: &[(String, String)]) -> Vec<(String, String)> {
    let mut seen: Vec<String> = Vec::new();
    let mut out = Vec::new();
    for (name, text) in sheet {
        let key = name.trim().to_lowercase();
        if key.is_empty() || key == COMMENT.to_lowercase() || seen.contains(&key) {
            continue;
        }
        seen.push(key);
        out.push((name.clone(), board_text(text).to_string()));
    }
    out
}

/// What differs between a schematic component's parameters and a board component's list.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ParameterChange {
    /// Names (board spelling) whose text changes.
    pub changed: Vec<String>,
    /// Names the board gets.
    pub new: Vec<String>,
    /// Names the board loses.
    pub removed: Vec<String>,
    /// The board component's list after the change: board order and spelling kept, new names at the end.
    pub set: Vec<(String, String)>,
}

impl ParameterChange {
    /// `2 changed (Value, Tolerance), 1 new (Rating), 1 removed (Old)`.
    pub fn summary(&self) -> String {
        let mut parts = Vec::new();
        for (n, word) in [
            (&self.changed, "changed"),
            (&self.new, "new"),
            (&self.removed, "removed"),
        ] {
            if !n.is_empty() {
                parts.push(format!("{} {word} ({})", n.len(), n.join(", ")));
            }
        }
        parts.join(", ")
    }
}

/// Compare the parameters of a schematic component (`sheet`, as stored) with a board component's list.
/// `None` = no difference.
pub fn compare(sheet: &[(String, String)], board: &[(String, String)]) -> Option<ParameterChange> {
    let design = transferred(sheet);
    let find = |name: &str| {
        let key = name.trim().to_lowercase();
        design
            .iter()
            .find(|(n, _)| n.trim().to_lowercase() == key)
            .map(|(_, t)| t.as_str())
    };
    let mut ch = ParameterChange::default();
    for (name, text) in board {
        match find(name) {
            Some(t) if same_text(t, text) => ch.set.push((name.clone(), text.clone())),
            Some(t) => {
                ch.changed.push(name.clone());
                ch.set.push((name.clone(), t.to_string()));
            }
            // an empty text is the same as no parameter: nothing to remove
            None if text.is_empty() => ch.set.push((name.clone(), text.clone())),
            None => ch.removed.push(name.clone()),
        }
    }
    for (name, text) in &design {
        let key = name.trim().to_lowercase();
        if text.is_empty() || board.iter().any(|(n, _)| n.trim().to_lowercase() == key) {
            continue;
        }
        ch.new.push(name.clone());
        ch.set.push((name.clone(), text.clone()));
    }
    (!ch.changed.is_empty() || !ch.new.is_empty() || !ch.removed.is_empty()).then_some(ch)
}

/// One edit of a schematic component's parameters that brings them in line with a board component's list
/// (QUEUE Q-117: Update Schematics / Show Differences › Update Design of a `Different Parameters` difference).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ParamEdit {
    /// The text of a parameter object becomes `text`.
    Set {
        doc: String,
        id: tr_model::sch::SchId,
        name: String,
        text: String,
    },
    /// A new parameter `name` = `text` on the part object `part` (hidden, at the part's location).
    Add {
        doc: String,
        part: tr_model::sch::SchId,
        name: String,
        text: String,
    },
    /// The parameter object is removed.
    Remove {
        doc: String,
        id: tr_model::sch::SchId,
        name: String,
    },
}

impl ParamEdit {
    pub fn doc(&self) -> &str {
        match self {
            ParamEdit::Set { doc, .. }
            | ParamEdit::Add { doc, .. }
            | ParamEdit::Remove { doc, .. } => doc,
        }
    }
    pub fn name(&self) -> &str {
        match self {
            ParamEdit::Set { name, .. }
            | ParamEdit::Add { name, .. }
            | ParamEdit::Remove { name, .. } => name,
        }
    }
}

/// `1 changed (Value), 1 new (Rating), 1 removed (Old)` of a list of edits (a name counts once however many parts
/// carry it).
pub fn edits_summary(edits: &[ParamEdit]) -> String {
    let mut changed: Vec<&str> = Vec::new();
    let mut new: Vec<&str> = Vec::new();
    let mut removed: Vec<&str> = Vec::new();
    for e in edits {
        let v = match e {
            ParamEdit::Set { .. } => &mut changed,
            ParamEdit::Add { .. } => &mut new,
            ParamEdit::Remove { .. } => &mut removed,
        };
        if !v.iter().any(|n| n.eq_ignore_ascii_case(e.name())) {
            v.push(e.name());
        }
    }
    let mut parts = Vec::new();
    for (n, word) in [(changed, "changed"), (new, "new"), (removed, "removed")] {
        if !n.is_empty() {
            parts.push(format!("{} {word} ({})", n.len(), n.join(", ")));
        }
    }
    parts.join(", ")
}

/// The sheet text for a board text (an empty board text is shown – and stored on the sheet – as `*`).
fn sheet_text(board: &str) -> &str {
    if board.is_empty() {
        "*"
    } else {
        board
    }
}

/// The way back of [`compare`]: the edits that make the parameters of a schematic component (`params`: every
/// parameter object of every part; `parts`: every part object, first part first) equal to a board component's
/// list, so that [`compare`] then finds no difference. Every part of a multi-part component gets the same edit.
/// `Err` = the sentence why the schematic cannot take the list: a parameter whose sheet text shows another
/// parameter (`=Name`) would have to change – that parameter is the one to change.
pub fn back(
    params: &[crate::SheetParam],
    parts: &[(String, tr_model::sch::SchId)],
    board: &[(String, String)],
) -> Result<Vec<ParamEdit>, String> {
    let key = |n: &str| n.trim().to_lowercase();
    let first = parts.first().map(|p| p.1);
    let own: Vec<(String, String)> = params
        .iter()
        .filter(|p| Some(p.part) == first)
        .map(|p| (p.name.clone(), p.text.clone()))
        .collect();
    let design = transferred(&own);
    let mut out = Vec::new();
    for (name, text) in board {
        let k = key(name);
        match design.iter().find(|(n, _)| key(n) == k) {
            Some((_, t)) if same_text(t, text) => {}
            Some(_) => {
                for (doc, part) in parts {
                    let Some(p) = params
                        .iter()
                        .find(|p| p.part == *part && p.doc == *doc && key(&p.name) == k)
                    else {
                        continue;
                    };
                    if p.text.trim_start().starts_with('=') {
                        return Err(format!(
                            "parameter {} shows {}; change that parameter",
                            p.name,
                            p.text.trim()
                        ));
                    }
                    out.push(ParamEdit::Set {
                        doc: doc.clone(),
                        id: p.id,
                        name: p.name.clone(),
                        text: sheet_text(text).to_string(),
                    });
                }
            }
            // an empty text is the same as no parameter: nothing to add
            None if text.is_empty() => {}
            None => {
                for (doc, part) in parts {
                    out.push(ParamEdit::Add {
                        doc: doc.clone(),
                        part: *part,
                        name: name.clone(),
                        text: text.clone(),
                    });
                }
            }
        }
    }
    for (name, text) in &design {
        let k = key(name);
        if text.is_empty() || board.iter().any(|(n, _)| key(n) == k) {
            continue;
        }
        // every object of that name goes (a second one of the same name would take its place otherwise)
        for p in params.iter().filter(|p| key(&p.name) == k) {
            out.push(ParamEdit::Remove {
                doc: p.doc.clone(),
                id: p.id,
                name: p.name.clone(),
            });
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn l(v: &[(&str, &str)]) -> Vec<(String, String)> {
        v.iter()
            .map(|(a, b)| (a.to_string(), b.to_string()))
            .collect()
    }

    #[test]
    fn the_comment_the_order_the_case_of_a_name_and_an_empty_text_are_no_difference() {
        let sheet = l(&[
            ("Comment", "10k"),
            ("Value", "10k"),
            ("Tolerance", "1%"),
            ("Note", "*"),
            ("Blank", ""),
        ]);
        let board = l(&[("TOLERANCE", "1%"), ("Value", "10k"), ("Note", "")]);
        assert_eq!(compare(&sheet, &board), None);
        // a board-only parameter without text is no difference either
        let board = l(&[("Value", "10k"), ("Tolerance", "1%"), ("Old", "")]);
        assert_eq!(compare(&sheet, &board), None);
    }

    #[test]
    fn a_special_string_in_the_other_notation_is_the_same_text_and_is_not_rewritten() {
        let sheet = l(&[("Title", "=Value"), ("Value", "4k7")]);
        let board = l(&[("Title", "{Value}"), ("Value", "10k")]);
        let ch = compare(&sheet, &board).unwrap();
        assert_eq!(ch.changed, vec!["Value"]);
        assert_eq!(ch.set, l(&[("Title", "{Value}"), ("Value", "4k7")]));
    }

    #[test]
    fn numbers_compare_as_text_so_trailing_zeros_or_a_decimal_comma_are_a_change() {
        // N-094 answer B (measured in RefEDA): every pair below is a change, the board gets the sheet text
        for (sheet, board) in [
            ("1.50", "1.5"),
            ("1,5", "1.5"),
            ("0,254", "0.254"),
            ("1,500", "1.5"),
            ("1.000", "1"),
            ("0603", "603"),
            ("007", "7"),
            ("1.10", "1.1"),
            (".5", "0.5"),
            ("+1.5", "1.5"),
            ("-0", "0"),
            ("1.50k", "1.5k"),
            ("1.50V", "1.5V"),
            ("1.6", "1.5"),
        ] {
            assert!(!same_text(sheet, board), "{sheet} / {board}");
            let ch = compare(&l(&[("Value", sheet)]), &l(&[("Value", board)]))
                .unwrap_or_else(|| panic!("{sheet} / {board} must be a change"));
            assert_eq!(ch.changed, vec!["Value"]);
            assert_eq!(ch.set, l(&[("Value", sheet)]));
        }
        assert_eq!(
            compare(&l(&[("Size", "1.5")]), &l(&[("Size", "1.5")])),
            None
        );
    }

    #[test]
    fn changed_new_and_removed_parameters_keep_the_board_order_and_spelling() {
        let sheet = l(&[
            ("Rating", "50V"),
            ("value", "4k7"),
            ("Tolerance", "1%"),
            ("Empty", "*"),
        ]);
        let board = l(&[("Old", "x"), ("Tolerance", "1%"), ("Value", "10k")]);
        let ch = compare(&sheet, &board).unwrap();
        assert_eq!(ch.changed, vec!["Value"]);
        assert_eq!(ch.new, vec!["Rating"]);
        assert_eq!(ch.removed, vec!["Old"]);
        assert_eq!(
            ch.set,
            l(&[("Tolerance", "1%"), ("Value", "4k7"), ("Rating", "50V")])
        );
        assert_eq!(
            ch.summary(),
            "1 changed (Value), 1 new (Rating), 1 removed (Old)"
        );
        // the list the board gets is in line with the sheet
        assert_eq!(compare(&sheet, &ch.set), None);
    }

    #[test]
    fn a_text_set_to_empty_on_the_sheet_empties_the_board_text() {
        let sheet = l(&[("Value", "*")]);
        let board = l(&[("Value", "10k")]);
        let ch = compare(&sheet, &board).unwrap();
        assert_eq!(ch.set, l(&[("Value", "")]));
        assert_eq!(compare(&sheet, &ch.set), None);
    }

    #[test]
    fn a_name_listed_twice_on_the_sheet_counts_once() {
        let sheet = l(&[("Value", "10k"), ("VALUE", "22k")]);
        assert_eq!(transferred(&sheet), l(&[("Value", "10k")]));
        assert_eq!(compare(&sheet, &l(&[("Value", "10k")])), None);
    }

    fn sp(part: u32, id: u32, name: &str, text: &str) -> crate::SheetParam {
        crate::SheetParam {
            doc: "A.SchDoc".into(),
            part: tr_model::sch::SchId(part),
            id: tr_model::sch::SchId(id),
            name: name.into(),
            text: text.into(),
        }
    }

    /// The sheet after the edits, first part (what the next compile reads).
    fn apply(
        params: &[crate::SheetParam],
        edits: &[ParamEdit],
        part: u32,
    ) -> Vec<(String, String)> {
        let mut v: Vec<(u32, String, String)> = params
            .iter()
            .filter(|p| p.part.0 == part)
            .map(|p| (p.id.0, p.name.clone(), p.text.clone()))
            .collect();
        for e in edits {
            match e {
                ParamEdit::Set { id, text, .. } => {
                    if let Some(x) = v.iter_mut().find(|x| x.0 == id.0) {
                        x.2 = text.clone();
                    }
                }
                ParamEdit::Add {
                    part: p,
                    name,
                    text,
                    ..
                } if p.0 == part => v.push((999, name.clone(), text.clone())),
                ParamEdit::Add { .. } => {}
                ParamEdit::Remove { id, .. } => v.retain(|x| x.0 != id.0),
            }
        }
        v.into_iter().map(|x| (x.1, x.2)).collect()
    }

    #[test]
    fn the_way_back_makes_the_sheet_equal_to_the_board_on_every_part() {
        let params = vec![
            sp(1, 10, "Comment", "10k"),
            sp(1, 11, "Value", "4k7"),
            sp(1, 12, "Rating", "50V"),
            sp(1, 13, "Note", "x"),
            sp(2, 20, "Comment", "10k"),
            sp(2, 21, "Value", "4k7"),
            sp(2, 22, "Rating", "50V"),
            sp(2, 23, "Note", "x"),
        ];
        let parts = vec![
            ("A.SchDoc".to_string(), tr_model::sch::SchId(1)),
            ("A.SchDoc".to_string(), tr_model::sch::SchId(2)),
        ];
        let board = l(&[("VALUE", "10k"), ("Old", "y"), ("Note", ""), ("Blank", "")]);
        let e = back(&params, &parts, &board).unwrap();
        assert_eq!(
            edits_summary(&e),
            "2 changed (Value, Note), 1 new (Old), 1 removed (Rating)"
        );
        // 2 parts × (2 set + 1 add + 1 remove)
        assert_eq!(e.len(), 8);
        for part in [1, 2] {
            let after = apply(&params, &e, part);
            assert_eq!(compare(&after, &board), None, "part {part}: {after:?}");
        }
        // the Comment parameter is never touched, the empty board text is a `*` on the sheet
        assert!(e.iter().all(|x| x.name() != "Comment"));
        assert!(e.contains(&ParamEdit::Set {
            doc: "A.SchDoc".into(),
            id: tr_model::sch::SchId(13),
            name: "Note".into(),
            text: "*".into(),
        }));
    }

    #[test]
    fn a_sheet_text_that_shows_another_parameter_is_not_overwritten() {
        let params = vec![sp(1, 10, "Title", "=Value"), sp(1, 11, "Value", "1")];
        let parts = vec![("A.SchDoc".to_string(), tr_model::sch::SchId(1))];
        // the same text in the board notation is no edit
        let e = back(&params, &parts, &l(&[("Title", "{Value}"), ("Value", "1")])).unwrap();
        assert!(e.is_empty());
        let err = back(&params, &parts, &l(&[("Title", "other"), ("Value", "1")])).unwrap_err();
        assert_eq!(err, "parameter Title shows =Value; change that parameter");
    }

    #[test]
    fn a_name_listed_twice_on_the_sheet_goes_whole_when_the_board_lacks_it() {
        let params = vec![sp(1, 10, "Old", "a"), sp(1, 11, "OLD", "b")];
        let parts = vec![("A.SchDoc".to_string(), tr_model::sch::SchId(1))];
        let e = back(&params, &parts, &[]).unwrap();
        assert_eq!(e.len(), 2);
        assert!(apply(&params, &e, 1).is_empty());
    }
}
