//! WAS-IS files (QUEUE Q-106): the designator change list PCB Re-Annotate writes and Tools › Annotation › Back
//! Annotate Schematics reads. Everything here is the behaviour RefEDA showed (reports/refeda-session/README.md
//! Item 6d, D-106); the ECO file syntax is NOT known and is not read.
//!
//! Writer: one line per renamed part `<old> <new>`, a single space, CRLF, ASCII, no header, no trailing blank line.
//! Reader: a line is `<old> <new>` with exactly one space; a CR before the LF is optional. Anything else (a tab,
//! two or more spaces, a leading / trailing space, a blank line, one token) is an invalid record; the valid lines are
//! still applied. `<old>` is matched case-insensitively, `<new>` is taken verbatim; all changes are made against
//! the designators as they are (a swap `R1 R2` / `R2 R1` works, no chaining); a part with a locked designator is
//! not changed; there is no check that the new designators are unique.

use crate::annotate::Change;

/// One valid line of a WAS-IS file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Record {
    /// 1-based line number in the file.
    pub line: usize,
    pub old: String,
    pub new: String,
}

/// A WAS-IS file split into its valid records and the line numbers of the invalid ones.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WasFile {
    pub records: Vec<Record>,
    /// 1-based line numbers of invalid records.
    pub invalid: Vec<usize>,
}

/// Read a WAS-IS file's text (see the module comment for the rules).
pub fn parse(text: &str) -> WasFile {
    let mut out = WasFile::default();
    let body = text.strip_suffix('\n').unwrap_or(text);
    if text.is_empty() {
        return out;
    }
    for (i, raw) in body.split('\n').enumerate() {
        let line = raw.strip_suffix('\r').unwrap_or(raw);
        let mut it = line.split(' ');
        match (it.next(), it.next(), it.next()) {
            (Some(old), Some(new), None) if valid_token(old) && valid_token(new) => {
                out.records.push(Record {
                    line: i + 1,
                    old: old.to_string(),
                    new: new.to_string(),
                })
            }
            _ => out.invalid.push(i + 1),
        }
    }
    out
}

fn valid_token(t: &str) -> bool {
    !t.is_empty() && !t.chars().any(char::is_whitespace)
}

/// The text of a WAS-IS file for `(old, new)` pairs, in the given order.
pub fn write(pairs: &[(String, String)]) -> String {
    pairs.iter().map(|(o, n)| format!("{o} {n}\r\n")).collect()
}

/// What applying a WAS-IS file to the project's parts gave.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Outcome {
    /// The new Proposed column (same length and order as the parts).
    pub proposed: Vec<Change>,
    /// Parts whose designator changed.
    pub changed: usize,
    /// Records whose old designator belongs to a part with a locked designator.
    pub locked: Vec<Record>,
    /// Records whose old designator no part has.
    pub missing: Vec<Record>,
}

/// Apply `file` to parts whose designators are `current` (`locked[i]` = part `i`'s designator is locked).
pub fn apply(file: &WasFile, current: &[Change], locked: &[bool]) -> Outcome {
    let mut out = Outcome {
        proposed: current.to_vec(),
        ..Default::default()
    };
    let mut touched = vec![false; current.len()];
    for r in &file.records {
        let hits: Vec<usize> = (0..current.len())
            .filter(|&i| current[i].designator.eq_ignore_ascii_case(&r.old))
            .collect();
        if hits.is_empty() {
            out.missing.push(r.clone());
            continue;
        }
        if hits
            .iter()
            .any(|&i| locked.get(i).copied().unwrap_or(false))
        {
            out.locked.push(r.clone());
            continue;
        }
        for i in hits {
            out.proposed[i].designator = r.new.clone();
            touched[i] = true;
        }
    }
    out.changed = (0..current.len())
        .filter(|&i| touched[i] && out.proposed[i] != current[i])
        .count();
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn c(d: &str) -> Change {
        Change {
            designator: d.into(),
            part: 1,
        }
    }

    #[test]
    fn the_file_re_annotate_wrote_is_read_back() {
        // the 14 bytes PCB Re-Annotate wrote (Item 6d)
        let f = parse("R2 R1\r\nR1 R2\r\n");
        assert!(f.invalid.is_empty());
        assert_eq!(f.records.len(), 2);
        let o = apply(&f, &[c("R1"), c("R2")], &[false, false]);
        assert_eq!(
            o.proposed,
            vec![c("R2"), c("R1")],
            "swap at once, no chaining"
        );
        assert_eq!(o.changed, 2);
        assert!(o.locked.is_empty() && o.missing.is_empty());
    }

    #[test]
    fn writer_gives_the_measured_bytes() {
        let t = write(&[("R2".into(), "R1".into()), ("R1".into(), "R2".into())]);
        assert_eq!(t.as_bytes(), b"R2 R1\r\nR1 R2\r\n");
        assert_eq!(write(&[]), "");
    }

    #[test]
    fn tab_blank_line_and_extra_spaces_are_three_invalid_records() {
        // varA: `R1<TAB>R2` LF, blank line, `   R2    R1   ` → 3 Invalid Records, no change
        let f = parse("R1\tR2\n\n   R2    R1   ");
        assert_eq!(f.invalid, vec![1, 2, 3]);
        let o = apply(&f, &[c("R1"), c("R2")], &[false, false]);
        assert_eq!(o.changed, 0);
    }

    #[test]
    fn old_matches_case_insensitively_new_is_verbatim_missing_and_one_token() {
        // varB: `r1 r2`, `R2 R1`, `X9 X10`, `R3` → 1 invalid (R3), 1 missing (X9), R1→r2, R2→R1
        let f = parse("r1 r2\r\nR2 R1\r\nX9 X10\r\nR3\r\n");
        assert_eq!(f.invalid, vec![4]);
        let o = apply(&f, &[c("R1"), c("R2")], &[false, false]);
        assert_eq!(o.proposed, vec![c("r2"), c("R1")]);
        assert_eq!(o.changed, 2);
        assert_eq!(o.missing.len(), 1);
        assert_eq!(o.missing[0].old, "X9");
    }

    #[test]
    fn lf_only_accepted_blank_and_double_space_invalid_no_collision_check() {
        // varC: `R1 R2`, blank, `R2  R1` (LF) → 2 invalid, 1 change, R2 twice
        let f = parse("R1 R2\n\nR2  R1\n");
        assert_eq!(f.invalid, vec![2, 3]);
        let o = apply(&f, &[c("R1"), c("R2")], &[false, false]);
        assert_eq!(o.proposed, vec![c("R2"), c("R2")]);
        assert_eq!(o.changed, 1);
    }

    #[test]
    fn locked_designator_is_not_changed_and_every_sub_part_follows() {
        let f = parse("U1 U7\r\nR1 R9\r\n");
        let parts = [c("U1"), c("U1"), c("R1")];
        let o = apply(&f, &parts, &[false, false, true]);
        assert_eq!(o.proposed, vec![c("U7"), c("U7"), c("R1")]);
        assert_eq!(o.changed, 2);
        assert_eq!(o.locked.len(), 1);
        assert_eq!(o.locked[0].line, 2);
    }

    #[test]
    fn empty_file_has_no_records() {
        assert_eq!(parse(""), WasFile::default());
        assert_eq!(parse("\r\n").invalid, vec![1]);
    }
}
